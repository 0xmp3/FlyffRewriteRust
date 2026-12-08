//! `/bot` (fork addition, session 49; `Documents/Flyff/notes/playerbots.md`, "Session 49"): the GM's line to the
//! playerbots. The game server cannot tell a bot from a player (no marker on the account), but the bot host runs in the
//! server's process: the line goes over the GM's server channel ([`ServerRequest::Bot`]) to the host, which answers the
//! issuer with `[System]` lines (`flyff-server` `admin/gm_reload.rs`, `flyff-bot` `playerbots/desk.rs`).

use crate::gm::requests::ServerRequest;
use crate::gm::{CmdArgs, CmdCtx, CmdDone, CmdError, CmdResult};

/// The reply when the server cannot be asked (a disconnected sink, as in tests, or a full one).
pub const NOT_AVAILABLE: &str = "/bot is not available here";

/// `/bot <list | info | summon | name|near|all words...>`: passed whole to the bot host; nothing at all is the usage line.
pub fn bot(cx: &mut CmdCtx<'_, '_>, args: &mut CmdArgs<'_>) -> CmdResult {
    let who = cx.self_player.ok_or(CmdError::NeedsSelf)?;
    let line = args.last_full();
    if line.trim().is_empty() {
        return Err(CmdError::Usage);
    }
    let Some(gm) = cx.ctx.entry(who).map(|e| e.character) else {
        return Err(CmdError::NeedsSelf);
    };
    let gm_name = cx
        .ctx
        .worlds
        .player(who.0)
        .and_then(|m| m.player())
        .map(|p| p.ident.name.clone())
        .unwrap_or_default();
    if cx.svc.gm.server_requests.send(ServerRequest::Bot {
        gm,
        gm_name,
        line: line.trim().to_owned(),
    }) {
        Ok(CmdDone::default())
    } else {
        Err(CmdError::Refused(NOT_AVAILABLE.to_owned()))
    }
}
