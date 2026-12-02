//! WebSocket client helpers for the echo skeleton tests and the bot.

use anyhow::{Context, Result};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// A connected client socket.
pub type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Connects to `url` (`ws://host:port/ws`).
pub async fn connect(url: &str) -> Result<Client> {
    let (ws, _resp) = tokio_tungstenite::connect_async(url)
        .await
        .with_context(|| format!("connect {url}"))?;
    Ok(ws)
}

/// Sends one binary frame.
pub async fn send(ws: &mut Client, data: Vec<u8>) -> Result<()> {
    ws.send(Message::Binary(Bytes::from(data)))
        .await
        .context("send")
}

/// Receives the next binary frame (skipping pings/pongs), with a timeout. `Ok(None)` when the peer
/// closed the connection; the close code is reported through `Err` of [`recv_close_code`] instead.
pub async fn recv_binary(ws: &mut Client, timeout: Duration) -> Result<Option<Vec<u8>>> {
    loop {
        match tokio::time::timeout(timeout, ws.next())
            .await
            .context("timed out waiting for a frame")?
        {
            Some(Ok(Message::Binary(b))) => return Ok(Some(b.to_vec())),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            Some(Ok(Message::Close(_))) | None => return Ok(None),
            Some(Ok(Message::Text(t))) => anyhow::bail!("unexpected text frame: {t}"),
            Some(Ok(Message::Frame(_))) => {}
            Some(Err(e)) => return Err(e).context("receive"),
        }
    }
}

/// Waits until the server closes the socket and returns its close code (if a close frame came).
pub async fn recv_close_code(ws: &mut Client, timeout: Duration) -> Result<Option<u16>> {
    loop {
        match tokio::time::timeout(timeout, ws.next())
            .await
            .context("timed out waiting for the close frame")?
        {
            Some(Ok(Message::Close(frame))) => return Ok(frame.map(|f| u16::from(f.code))),
            None => return Ok(None),
            Some(Ok(_)) => {}
            Some(Err(_)) => return Ok(None),
        }
    }
}

// ---- protocol helpers (WP-NET-01..03 tests, flyff-bot) --------------------------------------------------

use flyff_proto::{PROTO_HASH, pb};
use prost::Message as _;

/// One server frame: the raw bytes and the decoded `ServerBatch`.
#[derive(Debug, Clone)]
pub struct Frame {
    /// The WebSocket message as received.
    pub raw: Vec<u8>,
    /// Decoded.
    pub batch: pb::ServerBatch,
}

/// Encodes one client message as the `ClientEnvelope` frame the server expects.
pub fn encode(msg: impl Into<pb::client_envelope::Msg>) -> Vec<u8> {
    pb::ClientEnvelope {
        msg: Some(msg.into()),
    }
    .encode_to_vec()
}

/// Sends one client message.
pub async fn send_msg(ws: &mut Client, msg: impl Into<pb::client_envelope::Msg>) -> Result<()> {
    send(ws, encode(msg)).await
}

/// Receives and decodes the next frame; `Ok(None)` when the peer closed.
pub async fn recv_frame(ws: &mut Client, timeout: Duration) -> Result<Option<Frame>> {
    match recv_binary(ws, timeout).await? {
        Some(raw) => {
            let batch = flyff_proto::decode_batch(&raw).context("decode ServerBatch")?;
            Ok(Some(Frame { raw, batch }))
        }
        None => Ok(None),
    }
}

/// Receives frames until a message satisfying `pick` arrives (returns it with its frame); other messages are
/// skipped.
pub async fn recv_until<T>(
    ws: &mut Client,
    timeout: Duration,
    mut pick: impl FnMut(&pb::ServerMsg) -> Option<T>,
) -> Result<(T, Frame)> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let frame = recv_frame(ws, left)
            .await?
            .context("the socket closed while waiting for a message")?;
        for m in &frame.batch.msgs {
            if let Some(t) = pick(m) {
                return Ok((t, frame.clone()));
            }
        }
    }
}

/// `Hello` with the right `proto_hash`; returns the `HelloAck` (the `CharList` that follows is left unread).
pub async fn hello(ws: &mut Client, token: &str) -> Result<pb::HelloAck> {
    send_msg(
        ws,
        pb::Hello {
            token: token.to_owned(),
            proto_hash: PROTO_HASH.to_owned(),
            client_build: "e2e".to_owned(),
            client_frame: 1,
            reattach: false,
        },
    )
    .await?;
    let (ack, _) = recv_until(ws, Duration::from_secs(5), |m| match &m.msg {
        Some(pb::server_msg::Msg::HelloAck(a)) => Some(a.clone()),
        _ => None,
    })
    .await?;
    Ok(ack)
}

/// `Hello`, then `EnterWorld` (the stub lobby sends the `Join` at once).
pub async fn enter_world(ws: &mut Client, token: &str) -> Result<()> {
    let ack = hello(ws, token).await?;
    anyhow::ensure!(
        ack.result == pb::hello_ack::Result::Ok as i32,
        "HelloAck {ack:?}"
    );
    send_msg(ws, pb::EnterWorld::default()).await
}
