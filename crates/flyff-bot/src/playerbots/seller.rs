//! A buff seller (step 6 of `notes/playerbots-town.md`; the user, 2026-12-09): a Full Assist or Ringmaster of level 45-105 that
//! stands in town and sells its buffs by trade. A player says "buff pls" in the general chat, the nearest seller answers
//! "trade me <price>", the player opens a trade and puts the penya in, the seller presses OK and confirms, then buffs the player.
//! Prices from 100k (level 45) to 1m (105), scaled like the shops' by the penya rate ([`price`]). It goes round Flaris, Saint
//! Morning and Darkon ([`super::town::buffer_town`]): when its time in a town is up, it flies off and turns up in the next one.
//!
//! Any trade a player opens with it counts as a purchase: a player who knows the price need not ask first. A trade without enough
//! penya is cancelled after a minute; whatever the player puts in beyond the price the seller keeps (as a player would).

use super::brain::{BUFF_GAP_FRAMES, hold_for, next_stat, practise_to};
use super::idle::{Ears, between, leave, wait_listening, walk};
use super::names::{Personality, mix};
use super::shop::ShopAccess;
use super::town::{Roster, Town};
use crate::bot::chat::Channel;
use crate::bot::trade::EndKind;
use crate::bot::{Bot, BotError, BotErrorKind, ChatKind};
use flyff_proto::pb;
use flyff_sim::num::Vec3;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// A buff request is answered only by sellers within this distance of the asker (m).
const HEAR_M: f32 = 30.0;
/// The seller waits this long for the asker's trade after its answer (frames: 45 s).
const TRADE_WAIT_FRAMES: u64 = 45 * 60;
/// A trade without the price in it is cancelled after this (frames: 60 s).
const PAY_WAIT_FRAMES: u64 = 60 * 60;
/// It walks to the buyer when farther than this (m).
const REACH_M: f32 = 6.0;
/// The same player is answered again only after this (frames: 20 s): one answer to "buff pls buff pls".
const ASK_AGAIN_FRAMES: u64 = 20 * 60;

/// The price of a seller's buffs (penya): 100k at level 45 to 1m at 105, in steps of 50k (the user, 2026-12-09: "level 45 assists
/// charge you like 100k, while the best buffs you can get are like 1m"), at x10 penya; scaled by the penya rate as the shops
/// ([`super::market::rate_scale`]).
pub fn price(level: u32, penya_rate: f32) -> u64 {
    let l = level.clamp(super::town::BUFFER_MIN_LEVEL, super::town::BUFFER_MAX_LEVEL);
    let span = u64::from(super::town::BUFFER_MAX_LEVEL - super::town::BUFFER_MIN_LEVEL);
    let base = 100_000 + 900_000 * u64::from(l - super::town::BUFFER_MIN_LEVEL) / span;
    let scaled = base as f64 * super::market::rate_scale(penya_rate);
    let step = if scaled >= 100_000.0 {
        50_000.0
    } else {
        1_000.0
    };
    ((scaled / step).round() * step).max(step) as u64
}

/// A price as 2006 chat writes it: "550k", "1m", "1.5m".
pub fn price_text(p: u64) -> String {
    if p >= 1_000_000 {
        let m = p as f64 / 1_000_000.0;
        let s = format!("{m:.1}");
        format!("{}m", s.trim_end_matches(".0"))
    } else if p >= 1_000 {
        format!("{}k", p / 1_000)
    } else {
        p.to_string()
    }
}

/// A line of the general chat that asks for buffs ("buff pls", "buffs?", "need buff"), not an advert ("S> ...", "selling") nor a
/// seller's answer.
pub fn is_request(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    let t = t.trim();
    (t.contains("buff") || t.split_whitespace().any(|w| w == "buf" || w == "bufs"))
        && !t.starts_with("s>")
        && !t.contains("selling")
        && !t.contains("wts")
        && !t.contains("trade me")
}

/// What a seller needs from the host.
pub struct SellCx<'a> {
    /// The teleports between the towns and the skill levels (admin calls).
    pub access: ShopAccess,
    /// Its personality (the stat build).
    pub personality: &'a Personality,
    /// The towns.
    pub towns: &'a [Town],
    /// The host's roster.
    pub roster: Roster,
    /// Its slot.
    pub slot: u32,
    /// `rates.gold_drop` (the price scale; 0 counts as 1).
    pub penya_rate: f32,
    /// It goes round the towns ([`super::town::TownBots::wander`]).
    pub wander: bool,
    /// Sales made (the host's counter).
    pub sales: &'a AtomicU64,
}

/// How a trade went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sale {
    /// Paid: the buffs follow.
    Paid,
    /// Closed or cancelled without the price.
    Unpaid,
}

const ANSWERS: &[&str] = &[
    "trade me {}",
    "trade me {}",
    "{}, trade me",
    "trade me {} n i buff u",
];
const ADVERTS: &[&str] = &[
    "S> lv{l} {j} buffs {p}, say buff pls",
    "S> {j} buffs {p}",
    "lv{l} {j} buffing {p}, trade me",
    "S> full buffs {p} here",
    "S> {j} buffs {p} anyone?",
];
const THANKS: &[&str] = &["ty", "gl", "ty gl", "np gl hf", "there u go", "ty, gl"];
const NOT_PAID: &[&str] = &["{} pls", "its {}", "need {} first"];

/// Picks one of `lines` by `seed`.
fn pick(lines: &'static [&'static str], seed: u64) -> &'static str {
    lines[(seed % lines.len() as u64) as usize] // BOUNDS: below the length
}

/// Its class as chat calls it.
fn job_word(b: &Bot) -> &'static str {
    use flyff_common::defs::job::JOB_RINGMASTER;
    if u32::try_from(b.skills().job).unwrap_or(0) == JOB_RINGMASTER {
        "rm"
    } else {
        "fa"
    }
}

/// Spends its stat points by its build (a town bot runs no brain, which does it for the hunters).
async fn spend_stats(b: &mut Bot, p: &Personality) -> Result<(), BotError> {
    let mut spent = [0u32; 4];
    for _ in 0..100 {
        let gp = b.fight().vitals.gp;
        if gp <= 0 {
            break;
        }
        for _ in 0..gp.min(super::brain::STAT_BURST) {
            let stat = next_stat(p, &spent);
            b.send(pb::IncStatLevel { stat_id: stat });
            if let Some(s) = spent.get_mut((stat - 100) as usize) {
                *s += 1;
            }
        }
        b.run_frames(super::brain::STAT_BURST_FRAMES).await?;
    }
    Ok(())
}

/// The town it is in now (the nearest town's index), if any within 300 m.
fn town_here(b: &Bot, towns: &[Town]) -> Option<usize> {
    let here = b.pos()?;
    let world = b.world().world.as_ref().map_or(0, |w| w.id);
    towns
        .iter()
        .enumerate()
        .filter(|(_, t)| t.world == world)
        .map(|(i, t)| (i, (t.anchor.x - here.x).hypot(t.anchor.z - here.z)))
        .filter(|(_, d)| *d < 300.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Flies off and turns up in town `to` on its spot there.
async fn move_on(
    b: &mut Bot,
    cx: &SellCx<'_>,
    to: usize,
    stop: &AtomicBool,
) -> Result<(), BotError> {
    let Some(town) = cx.towns.get(to) else {
        return Ok(());
    };
    let seed = u64::from(b.me().id_player) ^ super::friends::now_s();
    let line = pick(&["gtg", "brb", "off to another town", "cya"], seed);
    b.chat(ChatKind::Say, line).await?;
    leave(b, seed, stop).await?;
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let spot = super::town::spot_in(town, cx.roster.number(cx.slot));
    let to_pos = Vec3::new(spot.x, spot.y + 1.0, spot.z);
    super::shop::go(b, &cx.access, town.world, to_pos).await?;
    if b.flying() {
        match b.land().await {
            Ok(()) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
            Err(e) => return Err(e),
        }
    }
    tracing::debug!(target: "playerbots", "{}: moved on to {}", b.me().name, town.key);
    Ok(())
}

/// The trade with `from` (it asked for it): accepted, OK and confirmed once the price is in; cancelled after a minute without it.
async fn sell(b: &mut Bot, from: u32, price: u64, stop: &AtomicBool) -> Result<Sale, BotError> {
    let ended0 = b.trade.ended.len();
    match b.trade_accept(from).await {
        Ok(()) => {}
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => return Ok(Sale::Unpaid),
        Err(e) => return Err(e),
    }
    let until = b.frame() + PAY_WAIT_FRAMES;
    let mut nagged = false;
    let mut last_ok = 0u64;
    let mut last_confirm = 0u64;
    while b.frame() < until && !stop.load(Ordering::Relaxed) {
        let Some(s) = b.trade.session.as_ref() else {
            break;
        };
        let paid = u64::from(s.theirs.gold) >= price;
        let now = b.frame();
        if paid && !s.mine.ok && now >= last_ok + 60 {
            // OK as soon as the price is in (whoever presses first; a change of the offer takes both OKs back)
            b.send(pb::TradeOkReq {});
            last_ok = now;
        } else if paid && s.last_confirm && !s.mine.confirmed && now >= last_confirm + 60 {
            b.send(pb::TradeConfirm {});
            last_confirm = now;
        } else if !paid && s.theirs.ok && !nagged {
            nagged = true;
            let line = pick(NOT_PAID, u64::from(from)).replace("{}", &price_text(price));
            b.chat(ChatKind::Say, &line).await?;
            continue;
        }
        b.run_frames(10).await?;
    }
    if b.trade.session.is_some() {
        match b.trade_cancel().await {
            Ok(()) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
            Err(e) => return Err(e),
        }
    }
    let paid = b
        .trade
        .ended
        .iter()
        .skip(ended0)
        .any(|e| e.kind == EndKind::Consent && u64::from(e.session.theirs.gold) >= price);
    Ok(if paid { Sale::Paid } else { Sale::Unpaid })
}

/// Casts every buff it has on player `to` (walks to it first when it stands away); the number cast.
async fn buff(b: &mut Bot, cx: &SellCx<'_>, to: u32) -> Result<u32, BotError> {
    let level = b.fight().vitals.level;
    if let (Some(here), Some(there)) = (b.pos(), b.world().pos_of(to))
        && (here.x - there.x).hypot(here.z - there.z) > REACH_M
    {
        let toward = Vec3::new(
            there.x
                + (here.x - there.x) * 3.0 / (here.x - there.x).hypot(here.z - there.z).max(1.0),
            there.y,
            there.z
                + (here.z - there.z) * 3.0 / (here.x - there.x).hypot(here.z - there.z).max(1.0),
        );
        let t = town_here(b, cx.towns).and_then(|t| cx.towns.get(t));
        walk(b, t, toward).await?;
    }
    let mut refused = super::skills::Refusals::default();
    let list: Vec<u32> = super::skills::party_buffs(b, level, cx.personality.archetype, &refused)
        .into_iter()
        .filter(|(_, self_only)| !self_only)
        .map(|(id, _)| id)
        .collect();
    let mut cast = 0u32;
    for skill in list {
        if b.world().pos_of(to).is_none() {
            break; // gone
        }
        hold_for(b, skill).await?;
        for _ in 0..3 {
            let r = b.use_skill(skill, to).await?;
            if r.accepted() {
                cast += 1;
                b.wait_cast_over(BUFF_GAP_FRAMES).await?;
                break;
            }
            if !r.texts.is_empty() {
                // a told reason (MP, range): the next buff
                refused.note(skill, b.frame());
                break;
            }
            // still in a motion
            b.run_frames(20).await?;
        }
    }
    Ok(cast)
}

/// Rests sitting while its MP is low (below a third), up to a minute.
async fn rest(b: &mut Bot, stop: &AtomicBool) -> Result<(), BotError> {
    let low = |b: &Bot| {
        let v = &b.fight().vitals;
        v.mp.is_some_and(|mp| v.mp_max_seen > 0 && mp * 3 < v.mp_max_seen)
    };
    if !low(b) {
        return Ok(());
    }
    super::idle::sit(b, true).await?;
    let until = b.frame() + 60 * 60;
    while low(b) && b.frame() < until && !stop.load(Ordering::Relaxed) {
        b.run_frames(60).await?;
    }
    super::idle::sit(b, false).await
}

/// A buff request heard and not answered yet: the asker, the line's sequence number, the frame to answer at.
struct Pending {
    obj: u32,
    seq: u64,
    at: u64,
}

/// The whole life of a buff seller in the world, until `stop`.
pub async fn run(b: &mut Bot, cx: &SellCx<'_>, stop: &AtomicBool) -> Result<(), BotError> {
    let seed = u64::from(b.me().id_player);
    // a request said while it sets up (stats, skills, the stick: seconds) is answered after
    let mut heard_after = b.fight.seq();
    spend_stats(b, cx.personality).await?;
    // its buffs far beyond a hunter's: better than the buff pang (level 7)
    let job = u32::try_from(b.skills().job).unwrap_or(0);
    let floors =
        super::skills::seller_practised(b.fight().vitals.level, job, cx.personality.archetype);
    practise_to(b, &cx.access, floors).await?;
    // the stick in hand (the cheers need it)
    hold_for(b, flyff_common::defs::skill::SI_ASS_CHEER_HASTE).await?;
    let level = b.fight().vitals.level;
    let my_price = price(level, cx.penya_rate);
    let me = b.obj_id();
    let mut trades_after = heard_after;
    let mut pending: Option<Pending> = None;
    let mut asked: BTreeMap<u32, u64> = BTreeMap::new();
    // the first advert a little after it arrives, so that sellers waking together do not speak at once
    let mut advert_at = b.frame() + between(seed, 7, 5, 30) * 60;
    let mut chat_at = b.frame() + between(seed, 12, 60, 180) * 60;
    let mut ears = Ears::default();
    let mut round = 0u64;
    let mut sitting = false;
    let mut fidget_at = b.frame() + between(seed, 8, 30, 90) * 60;
    tracing::info!(target: "playerbots", "{}: sells {} buffs at {} (lv{level})", b.me().name, job_word(b), price_text(my_price));
    while !stop.load(Ordering::Relaxed) {
        round += 1;
        let now = b.frame();
        // its time in this town is up: on to the next
        let due = cx
            .wander
            .then(|| {
                super::town::buffer_town(&cx.roster, cx.towns, cx.slot, super::friends::now_s())
            })
            .flatten();
        if let Some(to) = due
            && town_here(b, cx.towns).is_some_and(|here| here != to)
            && pending.is_none()
        {
            move_on(b, cx, to, stop).await?;
            heard_after = b.fight.seq();
            trades_after = heard_after;
            continue;
        }
        // a trade opened with it: a purchase
        let request = b
            .trade
            .requests
            .iter()
            .filter(|r| r.seq > trades_after)
            .map(|r| (r.seq, r.from))
            .next_back();
        if let Some((seq, from)) = request {
            trades_after = seq;
            pending = None;
            if sitting {
                super::idle::sit(b, false).await?;
                sitting = false;
            }
            match sell(b, from, my_price, stop).await? {
                Sale::Paid => {
                    let n = buff(b, cx, from).await?;
                    cx.sales.fetch_add(1, Ordering::Relaxed);
                    tracing::info!(target: "playerbots", "{}: sold {n} buffs for {}", b.me().name, price_text(my_price));
                    let r = mix(seed ^ now);
                    b.chat(ChatKind::Say, pick(THANKS, r)).await?;
                    hold_for(b, flyff_common::defs::skill::SI_ASS_CHEER_HASTE).await?;
                    rest(b, stop).await?;
                }
                Sale::Unpaid => {
                    tracing::debug!(target: "playerbots", "{}: a trade without the price", b.me().name);
                }
            }
            heard_after = b.fight.seq();
            continue;
        }
        // "buff pls" in the general chat, by a player near by
        let lines: Vec<(u64, u32, String)> = b
            .chat_log()
            .lines
            .iter()
            .filter(|l| l.seq > heard_after && l.channel == Channel::Ntf && l.obj != me)
            .map(|l| (l.seq, l.obj, l.text.clone()))
            .collect();
        if let Some(&(last, _, _)) = lines.last() {
            heard_after = last;
        }
        for (seq, obj, text) in &lines {
            // another seller answered this one first
            if let Some(p) = &pending
                && *seq > p.seq
                && text.to_ascii_lowercase().contains("trade me")
            {
                pending = None;
            }
            if pending.is_some() || !is_request(text) {
                continue;
            }
            if asked.get(obj).is_some_and(|f| now < f + ASK_AGAIN_FRAMES) {
                continue;
            }
            let near = match (b.pos(), b.world().pos_of(*obj)) {
                (Some(a), Some(c)) => (a.x - c.x).hypot(a.z - c.z),
                _ => f32::MAX,
            };
            tracing::debug!(target: "playerbots", "{}: heard {text:?} from {obj} at {near:.0} m (a player: {})", b.me().name, b.world().players().any(|e| e.id == *obj));
            if near > HEAR_M || !b.world().players().any(|e| e.id == *obj) {
                continue;
            }
            // the nearest answers first: a second per 6 m, and a little of its own
            let delay = 45 + (near * 10.0) as u64 + between(seed ^ *seq, 3, 0, 60);
            pending = Some(Pending {
                obj: *obj,
                seq: *seq,
                at: now + delay,
            });
        }
        if let Some(p) = &pending
            && now >= p.at
        {
            let line = pick(ANSWERS, mix(seed ^ p.seq)).replace("{}", &price_text(my_price));
            b.chat(ChatKind::Say, &line).await?;
            asked.insert(p.obj, now);
            // the trade may come: wait for it here (a minute at most), answering nothing else meanwhile
            let until = b.frame() + TRADE_WAIT_FRAMES;
            let obj = p.obj;
            pending = None;
            while b.frame() < until
                && !stop.load(Ordering::Relaxed)
                && !b
                    .trade
                    .requests
                    .iter()
                    .any(|r| r.seq > trades_after && r.from == obj)
            {
                b.run_frames(15).await?;
            }
            continue;
        }
        // an advert now and then
        if now >= advert_at {
            let r = mix(seed ^ round.wrapping_mul(0x9E37_79B9));
            let line = pick(ADVERTS, r)
                .replace("{l}", &level.to_string())
                .replace("{j}", job_word(b))
                .replace("{p}", &price_text(my_price));
            b.chat(ChatKind::Say, &line).await?;
            // the user's test of 2026-12-09: more often (was every 2.5-5.5 min)
            advert_at = now + between(r, 5, 50, 110) * 60;
        }
        // now and then: sits down, stands up, or steps to a free spot near by (the user: "move around a bit")
        if now >= fidget_at {
            let r = mix(seed ^ round.wrapping_mul(0x51_7CC1_B727));
            // mostly a walk: the user's second look (2026-12-09) saw none of them move
            match r % 6 {
                0 if !sitting => {
                    super::idle::sit(b, true).await?;
                    sitting = true;
                }
                1 if sitting => {
                    super::idle::sit(b, false).await?;
                    sitting = false;
                }
                2..=5 => {
                    if let Some(t) = town_here(b, cx.towns).and_then(|t| cx.towns.get(t)) {
                        let near = super::idle::free_spots(b, t, 25.0);
                        if !near.is_empty() {
                            if sitting {
                                super::idle::sit(b, false).await?;
                                sitting = false;
                            }
                            let to = near[((r >> 8) % near.len() as u64) as usize]; // BOUNDS: below the length
                            walk(b, Some(t), to.pos()).await?;
                        }
                    }
                }
                _ => {}
            }
            fidget_at = now + between(r, 9, 25, 70) * 60;
        }
        // a word now and then, as the people standing around (the user: less chatter once the sellers stopped hanging)
        if now >= chat_at {
            let r = mix(seed ^ round.wrapping_mul(0x2F1B_3C4D));
            let lines = super::idle::LINES;
            let line = lines[(r % lines.len() as u64) as usize]; // BOUNDS: below the length
            if !is_request(line) {
                b.chat(ChatKind::Say, line).await?;
            }
            chat_at = now + between(r, 13, 90, 200) * 60;
        }
        // and answers its name, as a hanger ([`super::idle::wait_listening`])
        if !wait_listening(b, Duration::from_millis(500), stop, &mut ears).await? {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_run_from_100k_to_1m_at_x10_penya() {
        assert_eq!(price(45, 10.0), 100_000);
        assert_eq!(price(75, 10.0), 550_000);
        assert_eq!(price(105, 10.0), 1_000_000);
        assert_eq!(price(30, 10.0), 100_000, "below 45: the lowest");
        // x1 penya: a tenth
        assert_eq!(price(45, 1.0), 10_000);
        assert_eq!(price(105, 1.0), 100_000);
        for l in 45..=105 {
            assert!(price(l, 10.0) >= price(l.saturating_sub(1).max(45), 10.0));
        }
    }

    #[test]
    fn prices_read_as_chat_writes_them() {
        assert_eq!(price_text(100_000), "100k");
        assert_eq!(price_text(550_000), "550k");
        assert_eq!(price_text(1_000_000), "1m");
        assert_eq!(price_text(1_500_000), "1.5m");
        assert_eq!(price_text(950), "950");
    }

    #[test]
    fn requests_are_told_from_adverts_and_answers() {
        for t in [
            "buff pls",
            "Buff plz",
            "buffs?",
            "need buff",
            "any rm? need buffs",
            "buf pls",
        ] {
            assert!(is_request(t), "{t}");
        }
        for t in [
            "S> fa buffs 300k",
            "selling buffs",
            "trade me 300k",
            "wts buffs",
            "hi",
            "lol",
        ] {
            assert!(!is_request(t), "{t}");
        }
    }

    #[test]
    fn every_line_fills_in() {
        for l in ANSWERS.iter().chain(NOT_PAID) {
            assert!(l.contains("{}"), "{l}");
        }
        for l in ADVERTS {
            assert!(l.contains("{p}"), "{l}");
        }
    }
}
