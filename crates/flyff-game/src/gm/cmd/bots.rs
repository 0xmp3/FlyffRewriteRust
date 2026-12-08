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

/// The player's character and name (the session's player only).
fn player_of(
    ctx: &crate::ctx::GameCtx<'_>,
    who: crate::ctx::PlayerRef,
) -> Option<(flyff_common::CharacterId, String)> {
    let character = ctx.entry(who)?.character;
    let name = ctx.worlds.player(who.0)?.player()?.ident.name.clone();
    Some((character, name))
}

/// `BotListReq` and `BotOrderReq` (the Playerbots window, `features.bot_window`): passed to the bot host, which answers with a
/// `BotListNtf`. Off: no answer. At most [`MAX_ORDER_BOTS`] names and [`MAX_ORDER_WORDS`] bytes of words.
pub fn on_window(
    svc: &mut crate::ctx::Services,
    ctx: &mut crate::ctx::GameCtx<'_>,
    who: crate::ctx::PlayerRef,
    scope: u32,
    order: Option<(Vec<String>, String)>,
) {
    if !ctx.cfg.rules.features.bot_window {
        return;
    }
    let Some((character, name)) = player_of(ctx, who) else {
        return;
    };
    let order = order.map(|(mut bots, mut words)| {
        bots.truncate(MAX_ORDER_BOTS);
        words.truncate(words.floor_char_boundary(MAX_ORDER_WORDS));
        (bots, words)
    });
    svc.gm.server_requests.send(ServerRequest::BotWindow {
        who: character,
        name,
        scope,
        order,
    });
}

/// The most bots one order names.
pub const MAX_ORDER_BOTS: usize = 8;
/// The longest words of an order (bytes).
pub const MAX_ORDER_WORDS: usize = 64;
