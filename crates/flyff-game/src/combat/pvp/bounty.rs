//! The bounty board (wanted board) of the pre-v8 PK system (`gameplay.game_version < 8`; v5 `__NPP_050308`, kept in V15's
//! `__VER < 8` branches, dropped by the rewrite's V15 plan). Research: `Documents\Flyff\v6-research\karma-catalog.md`,
//! "Bounty / wanted system".
//!
//! * **The murderer** (`m_idMurderer`, `SubPK`): a player PK-killed by another keeps that killer's character id
//!   ([`note_murderer`]). FIX: saved in the honor doc (v5 kept it in memory only, so a relog lost the right to a bounty).
//! * **Placing a bounty** at the "Guardian Master" (`Npc_Reward`, `MMI_INPUT_REWARD`): [`on_wanted_name`] answers the
//!   killer's name, [`on_wanted_gold`] takes 1 000 .. 200 000 000 penya plus a 10 % fee (destroyed) and adds it to the
//!   killer's entry (`OnNWWantedGold`, v5 src:WORLDSERVER/DPSrvr.cpp:9170-9210). The murderer stays set: the same victim
//!   can add more (KEEP).
//! * **The board** ([`BountyBoard`], v5 `CWantedList`, src:CoreServer/WantedList.cpp): one entry per wanted player, the
//!   gold summed, the message replaced only by a deposit of at least 30 % of the total, the end set to today 00:00 +
//!   30 d 23:59:30 at each deposit; [`on_wanted_list`] shows the top 100 not yet lapsed (`MMI_SHOW_REWARD`). Saved in
//!   `server_kv` ([`KV_BOUNTY_BOARD`]) at each change (v5: the `WANTED_STR` stored procedure).
//! * **Locating** ([`on_wanted_info`], `OnNWWantedInfo`, DPSrvr.cpp:9254-9298): a listed name, 1 000 penya taken only
//!   when the player is online; the answer is the position of that moment.
//! * **The payout** ([`pay_out`], the victim's `SubPK` -> core `GetReward` -> `OnCWWantedReward`, DPCoreClient.cpp:
//!   4127-4176): a PK kill of a wanted player removes the entry; if it has not lapsed its gold falls at the death spot as
//!   "P.K Reward" (`II_GOLD_REWARD`, a gold item: anyone may pick it up) and every player reads who got how much.
//!
//! v5 refreshed the board of the world servers every 10 minutes; here every request reads the live board.

use crate::chat::ingress::notice;
use crate::ctx::{GameCtx, PlayerRef, Services};
use crate::econ::mail::commit::{can_snapshot, snapshot_for_batch, submit};
use crate::item::loot::GroundItemMeta;
use crate::stats::out::Out;
use crate::tickets::TicketResult;
use crate::world::ItemDrop;
use flyff_common::CharacterId;
use flyff_common::defs::item::II_GOLD_REWARD;
use flyff_common::defs::text::{TID_GAME_LACKMONEY, TID_PK_REWARDNOTICE};
use flyff_common::math::Vec3;
use flyff_common::rng::GameRng;
use flyff_db::audit::ev;
use flyff_db::ops::DbOp;
use flyff_db::{AtomicBatch, AtomicKind};
use flyff_proto::pb;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// `MIN_INPUT_REWARD`: the smallest bounty.
pub const MIN_INPUT_REWARD: i64 = 1_000;
/// `MAX_INPUT_REWARD`: the largest single deposit.
pub const MAX_INPUT_REWARD: i64 = 200_000_000;
/// `WANTED_MSG_MAX`: the longest message (characters).
pub const WANTED_MSG_MAX: usize = 20;
/// `REQ_WANTED_GOLD`: the price of a position.
pub const REQ_WANTED_GOLD: i64 = 1_000;
/// `MAX_WANTED_LIST`: the board shows the highest 100.
pub const MAX_WANTED_LIST: usize = 100;
/// The `server_kv` key of the board (a JSON object `{ "<character id>": Bounty }`).
pub const KV_BOUNTY_BOARD: &str = "pk.bounty_board";

/// One wanted player (`WANTED_ENTRY`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounty {
    /// The wanted player's name when the last deposit was made (`szPlayer`).
    pub name: String,
    /// The sum of the deposits (`nGold`, `__int64`).
    pub gold: i64,
    /// When it lapses, unix seconds (`nEnd`).
    pub end_unix: i64,
    /// The message (`szMsg`).
    pub msg: String,
}

/// The board (v5 `CWantedList` of the core server), keyed by the wanted player's character id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BountyBoard {
    entries: BTreeMap<u32, Bounty>,
}

/// `CalcEnd()`: today 00:00 (UTC here) + 30 days 23:59:30.
pub fn end_of(now_unix: i64) -> i64 {
    now_unix.div_euclid(86_400) * 86_400 + 30 * 86_400 + 86_370
}

/// `MulDiv(gold, 10, 100)`: the fee, rounded to the nearest penya.
pub fn fee_of(gold: i64) -> i64 {
    (gold * 10 + 50).div_euclid(100)
}

impl BountyBoard {
    /// The board of `server_kv` (an unreadable value is an empty board, with a warning).
    pub fn load(server_kv: &BTreeMap<String, Value>) -> BountyBoard {
        let Some(v) = server_kv.get(KV_BOUNTY_BOARD) else {
            return BountyBoard::default();
        };
        match serde_json::from_value::<BTreeMap<String, Bounty>>(v.clone()) {
            Ok(map) => BountyBoard {
                entries: map
                    .into_iter()
                    .filter_map(|(k, b)| k.parse::<u32>().ok().map(|id| (id, b)))
                    .collect(),
            },
            Err(e) => {
                tracing::warn!(error = %e, "server_kv {KV_BOUNTY_BOARD} is unreadable: the bounty board starts empty");
                BountyBoard::default()
            }
        }
    }

    /// The board as stored in `server_kv`.
    pub fn to_value(&self) -> Value {
        let map: BTreeMap<String, &Bounty> = self
            .entries
            .iter()
            .map(|(k, b)| (k.to_string(), b))
            .collect();
        serde_json::to_value(map).unwrap_or(Value::Null)
    }

    fn save_op(&self) -> DbOp {
        DbOp::SetServerKv {
            key: KV_BOUNTY_BOARD.to_owned(),
            value: self.to_value(),
        }
    }

    /// `CWantedList::Write`: the lapsed entries are forgotten (v5: at least every 10 minutes; here before each deposit).
    fn forget_lapsed(&mut self, now_unix: i64) {
        self.entries.retain(|_, b| b.end_unix >= now_unix);
    }

    /// `CWantedList::SetEntry`: the deposit is added, the end is renewed, the message replaced only when the deposit
    /// is at least 30 % of the total before it (a new entry always takes it).
    pub fn deposit(&mut self, id: u32, name: &str, gold: i64, msg: &str, now_unix: i64) {
        self.forget_lapsed(now_unix);
        let end = end_of(now_unix);
        match self.entries.get_mut(&id) {
            Some(b) => {
                let replace = gold.saturating_mul(100) >= b.gold.saturating_mul(30);
                b.gold = b.gold.saturating_add(gold);
                b.end_unix = end;
                b.name = name.to_owned();
                if replace {
                    b.msg = msg.to_owned();
                }
            }
            None => {
                self.entries.insert(
                    id,
                    Bounty {
                        name: name.to_owned(),
                        gold,
                        end_unix: end,
                        msg: msg.to_owned(),
                    },
                );
            }
        }
    }

    /// `CWantedList::Write`: the entries not lapsed, highest bounty first (ties by the older id), at most 100. `name_of`
    /// is the character's name of today (`CWantedList::Rename`); `None` (deleted) is not listed.
    pub fn listed(
        &self,
        now_unix: i64,
        name_of: impl Fn(u32) -> Option<String>,
    ) -> Vec<(u32, String, &Bounty)> {
        let mut v: Vec<(u32, String, &Bounty)> = self
            .entries
            .iter()
            .filter(|(_, b)| b.end_unix >= now_unix)
            .filter_map(|(id, b)| name_of(*id).map(|name| (*id, name, b)))
            .collect();
        v.sort_by(|a, b| b.2.gold.cmp(&a.2.gold).then(a.0.cmp(&b.0)));
        v.truncate(MAX_WANTED_LIST);
        v
    }

    /// `GetReward`: the entry of `id` goes; its gold counts only when it has not lapsed.
    pub fn take(&mut self, id: u32, now_unix: i64) -> Option<(Bounty, i64)> {
        let b = self.entries.remove(&id)?;
        let gold = if b.end_unix >= now_unix { b.gold } else { 0 };
        Some((b, gold))
    }

    /// The entries (tests, the admin view).
    pub fn entries(&self) -> &BTreeMap<u32, Bounty> {
        &self.entries
    }
}

/// Before v8 only.
fn active(s: &Services) -> bool {
    flyff_rules::early::before_v8(s.stats.core().cfg.game_version)
}

fn now_unix(ctx: &GameCtx<'_>) -> i64 {
    ctx.clock.unix_ms.to_unix_time().0
}

/// The name of a character that still exists.
fn name_of(s: &Services, id: u32) -> Option<String> {
    s.presence
        .get(CharacterId(id))
        .filter(|e| e.owns_name())
        .map(|e| e.name.clone())
}

fn send(ctx: &mut GameCtx<'_>, who: PlayerRef, msg: impl Into<pb::server_msg::Msg>) {
    let mut out = Out::new();
    out.to_self(msg);
    out.flush(ctx, who.0);
}

/// `SubPK`: `m_idMurderer = pAttacker->m_idPlayer` on the victim (`victim` a player killed by the player `killer`).
pub fn note_murderer(ctx: &mut GameCtx<'_>, victim: flyff_common::ObjId, killer: CharacterId) {
    if let Some(p) = ctx.worlds.mover_mut(victim).and_then(|m| m.player_mut()) {
        p.pk.murderer = killer.0;
    }
}

/// `WantedNameReq`: the name of the last killer, `""` for none (or a character that no longer exists).
pub fn on_wanted_name(s: &mut Services, ctx: &mut GameCtx<'_>, who: PlayerRef) {
    if !active(s) {
        return;
    }
    let murderer = ctx
        .player(who)
        .and_then(|m| m.player())
        .map_or(0, |p| p.pk.murderer);
    let name = if murderer == 0 {
        String::new()
    } else {
        name_of(s, murderer).unwrap_or_default()
    };
    send(ctx, who, pb::WantedNameNtf { name });
}

/// `WantedGold`: a deposit on the last killer (see the module notes); anything not allowed is ignored.
pub fn on_wanted_gold(
    s: &mut Services,
    ctx: &mut GameCtx<'_>,
    who: PlayerRef,
    msg: pb::WantedGold,
) {
    if !active(s) {
        return;
    }
    let gold = i64::from(msg.gold);
    let text = msg.msg.trim_end_matches('\0');
    if text.is_empty()
        || text.chars().count() > WANTED_MSG_MAX
        || !(MIN_INPUT_REWARD..=MAX_INPUT_REWARD).contains(&gold)
    {
        return;
    }
    let Some(m) = ctx.player(who) else { return };
    let Some(p) = m.player() else { return };
    let (murderer, purse, depositor) = (
        p.pk.murderer,
        crate::item::gold::core::gold(m),
        p.ident.character_id.0,
    );
    if murderer == 0 {
        return;
    }
    let Some(name) = name_of(s, murderer) else {
        return;
    };
    let cost = gold + fee_of(gold);
    if purse < cost || !can_snapshot(ctx, who) {
        return;
    }
    crate::item::gold::add_gold(s, ctx, who, -cost, true);
    let now = now_unix(ctx);
    s.combat.bounty.deposit(murderer, &name, gold, text, now);
    // the purse and the board in one batch: a crash between two saves would leave the penya and the bounty
    let (snapshots, generation) = match snapshot_for_batch(s, ctx, who) {
        Some((snap, g)) => (vec![snap], Some(g)),
        None => (Vec::new(), None),
    };
    let batch = AtomicBatch {
        snapshots,
        ..AtomicBatch::of_ops(
            AtomicKind::Other("bounty_set"),
            vec![s.combat.bounty.save_op()],
        )
    };
    submit(s, ctx, who, generation, batch, |_, _, result| {
        if let TicketResult::Failed(e) = result {
            tracing::error!(error = ?e, "a bounty deposit could not be saved");
        }
    });
    crate::audit::emit_for(
        ctx,
        who,
        ev::CHAR_PK,
        json!({ "kind": "bounty_set", "wanted": murderer, "gold": gold, "fee": cost - gold, "by": depositor }),
    );
}

/// `WantedListReq`: the board.
pub fn on_wanted_list(s: &mut Services, ctx: &mut GameCtx<'_>, who: PlayerRef) {
    if !active(s) {
        return;
    }
    let now = now_unix(ctx);
    let entries = s
        .combat
        .bounty
        .listed(now, |id| name_of(s, id))
        .into_iter()
        .map(|(_, name, b)| pb::WantedEntry {
            name,
            gold: b.gold,
            end_unix: b.end_unix,
            msg: b.msg.clone(),
        })
        .collect();
    send(
        ctx,
        who,
        pb::WantedListNtf {
            now_unix: now,
            entries,
        },
    );
}

/// `WantedInfoReq`: the position of a listed player, 1 000 penya when that player is online.
pub fn on_wanted_info(
    s: &mut Services,
    ctx: &mut GameCtx<'_>,
    who: PlayerRef,
    msg: pb::WantedInfoReq,
) {
    if !active(s) {
        return;
    }
    let now = now_unix(ctx);
    let Some(wanted) = s
        .combat
        .bounty
        .listed(now, |id| name_of(s, id))
        .into_iter()
        .find_map(|(id, name, _)| (name == msg.name).then_some(CharacterId(id)))
    else {
        return;
    };
    let purse = ctx.player(who).map_or(0, crate::item::gold::core::gold);
    if purse < REQ_WANTED_GOLD {
        notice::defined(ctx, who, TID_GAME_LACKMONEY, Vec::new());
        return;
    }
    let target = s
        .presence
        .get(wanted)
        .and_then(|e| e.online)
        .map(|o| PlayerRef(o.obj));
    let place = target
        .and_then(|t| ctx.player(t))
        .map(|m| (m.core.pos, m.core.world));
    let mut answer = pb::WantedInfoNtf {
        pos: Some(pb::Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        }),
        online: false,
        world_id: 0,
        world_title: String::new(),
    };
    if let Some((pos, world)) = place {
        crate::item::gold::add_gold(s, ctx, who, -REQ_WANTED_GOLD, true);
        answer.pos = Some(pb::Vec3 {
            x: pos.x,
            y: pos.y,
            z: pos.z,
        });
        answer.online = true;
        answer.world_id = world.0;
        answer.world_title = ctx
            .worlds
            .world(world)
            .map(|w| w.title.clone())
            .unwrap_or_default();
    }
    send(ctx, who, answer);
}

/// The victim's `SubPK`: a wanted player PK-killed loses the entry; a bounty not lapsed falls at `pos` as P.K Reward
/// gold (pieces of at most `i32::MAX`) and every player reads `<killer> You were offered <gold> Penya as a reward,
/// because you got the Bounty <wanted>.` (the English text's order; v5 passed the two the other way round).
pub fn pay_out(
    s: &mut Services,
    ctx: &mut GameCtx<'_>,
    victim_id: CharacterId,
    killer_name: &str,
    pos: Vec3,
    world: flyff_common::WorldId,
    layer: flyff_common::LayerId,
) {
    if !active(s) {
        return;
    }
    let now = now_unix(ctx);
    let Some((bounty, gold)) = s.combat.bounty.take(victim_id.0, now) else {
        return;
    };
    ctx.persist.op(s.combat.bounty.save_op());
    if gold <= 0 {
        return;
    }
    let wanted = name_of(s, victim_id.0).unwrap_or(bounty.name);
    let mut left = gold;
    while left > 0 {
        let piece = left.min(i64::from(i32::MAX));
        left -= piece;
        let angle = ctx.rng.world(world).random_below(360) as f32;
        let meta = GroundItemMeta {
            owner: None,
            holder: None,
            drop_time: ctx.clock.game_ms,
            from_monster: false,
            event_monster: None,
            gold: None,
            respawned: false,
        };
        let drop = ItemDrop::gold_seed(II_GOLD_REWARD, piece as i32, pos, angle, meta);
        if ctx.worlds.spawn_item(world, layer, drop).is_err() {
            tracing::warn!(gold = piece, "the P.K Reward could not be placed");
        }
    }
    let template = ctx.data.texts.get(TID_PK_REWARDNOTICE).to_owned();
    let line = format!(
        "{killer_name} {}",
        fill(
            &template,
            &[&crate::item::gold::format_number(gold), &wanted]
        )
    );
    notice::system(s, ctx, &line);
}

/// `sprintf` of the `%s` / `%d` slots of a text, in order.
fn fill(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut args = args.iter();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' && matches!(chars.peek(), Some('s') | Some('d')) {
            chars.next();
            out.push_str(args.next().copied().unwrap_or(""));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_000_000;

    #[test]
    fn deposits_add_up_and_the_message_needs_thirty_percent() {
        let mut b = BountyBoard::default();
        b.deposit(7, "Killer", 10_000, "first", NOW);
        b.deposit(7, "Killer", 2_000, "small", NOW);
        assert_eq!(b.entries()[&7].gold, 12_000);
        assert_eq!(b.entries()[&7].msg, "first");
        b.deposit(7, "Killer", 4_000, "large", NOW);
        assert_eq!(b.entries()[&7].gold, 16_000);
        assert_eq!(b.entries()[&7].msg, "large");
        assert_eq!(b.entries()[&7].end_unix, end_of(NOW));
    }

    #[test]
    fn the_board_lists_the_highest_not_lapsed() {
        let mut b = BountyBoard::default();
        b.deposit(1, "A", 5_000, "a", NOW);
        b.deposit(2, "B", 9_000, "b", NOW);
        b.deposit(3, "C", 7_000, "c", NOW - 40 * 86_400);
        let names = |gone: u32| -> Vec<String> {
            b.listed(NOW, |id| (id != gone).then(|| format!("now{id}")))
                .into_iter()
                .map(|(_, name, _)| name)
                .collect()
        };
        assert_eq!(names(0), ["now2", "now1"], "by today's names");
        assert_eq!(names(2), ["now1"], "a deleted character is not listed");
    }

    #[test]
    fn a_deposit_does_not_revive_a_lapsed_bounty() {
        let mut b = BountyBoard::default();
        b.deposit(1, "A", 100_000_000, "old", NOW);
        b.deposit(2, "B", 5_000, "b", NOW);
        let later = end_of(NOW) + 1;
        b.deposit(1, "A", 1_000, "new", later);
        assert_eq!(b.entries().len(), 1);
        assert_eq!(b.entries()[&1].gold, 1_000);
        assert_eq!(b.entries()[&1].msg, "new");
    }

    #[test]
    fn a_payout_takes_the_entry_and_a_lapsed_one_pays_nothing() {
        let mut b = BountyBoard::default();
        b.deposit(1, "A", 5_000, "a", NOW);
        assert_eq!(b.take(1, NOW).map(|(_, g)| g), Some(5_000));
        assert!(b.take(1, NOW).is_none());
        b.deposit(2, "B", 5_000, "b", NOW);
        assert_eq!(b.take(2, end_of(NOW) + 1).map(|(_, g)| g), Some(0));
    }

    #[test]
    fn the_board_survives_server_kv() {
        let mut b = BountyBoard::default();
        b.deposit(42, "Killer", 1_000, "hi", NOW);
        let kv = BTreeMap::from([(KV_BOUNTY_BOARD.to_owned(), b.to_value())]);
        assert_eq!(BountyBoard::load(&kv), b);
    }

    #[test]
    fn fee_and_end_and_fill() {
        assert_eq!(fee_of(1_000), 100);
        assert_eq!(fee_of(1_005), 101);
        assert_eq!(end_of(86_400 * 10 + 5), 86_400 * 41 - 30);
        assert_eq!(
            fill("You were offered %s Penya ... Bounty %s.", &["1,000", "X"]),
            "You were offered 1,000 Penya ... Bounty X."
        );
    }
}
