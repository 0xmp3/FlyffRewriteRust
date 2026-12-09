//! What the town bots do in town (step 5 of `notes/playerbots-town.md`; the user's notes of 2026-12-09):
//! - **dressed like players**: every town bot (shop bots too: "right now they all look the same") wears the gear of its level
//!   ([`super::kit`], from level 1) and, more often than a hunter, a cash-shop look ([`super::fashion`]); from level 20 it carries a
//!   ride;
//! - **hangers** ([`Life::Hanger`], a third of the idlers, level 70-120; the buff sellers have a life of their own, [`super::seller`]): "a few high level bots in each
//!   town just hanging around and chatting, maybe moving ... maybe sitting down";
//! - **strollers** ([`Life::Stroller`], a third of the idlers; session 51, the user 2026-12-10: "few seen moving"): always on the
//!   move over the town's roads ([`super::roads`]): a stall to look at, a shopkeeper, the bank, the plaza, a street across town,
//!   a short stop at each;
//! - **cyclers** ([`Life::Cycler`], the other third): "goes to the bank (stays for a minute or two) > goes to get upgrades and shop
//!   around (5 minutes) > flys off (30 seconds ...) > logs out. Several bots all at different stages so they dont clash". After the
//!   flight a cycler stays logged out for a few minutes ([`super::gate::Gate::off_until`]) and comes back into town as another visit.

use super::gate::Gate;
use super::layout::Place;
use super::names::{Personality, mix};
use super::town::{Role, Roster, Town};
use crate::bot::chat::Channel;
use crate::bot::{Bot, BotError, BotErrorKind, ChatKind, WalkMode};
use flyff_proto::pb;
use flyff_sim::num::Vec3;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// What a town bot does with its time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    /// Stays, chats, sits, moves a little.
    Hanger,
    /// Bank, shops, flies off, logs out; comes back later.
    Cycler,
    /// Walks round the town, stop to stop.
    Stroller,
}

/// The life of `slot` (`None`: not an idler): by its rank, a hanger, a stroller, a cycler in turn (the hangers and the cyclers
/// that start at their leave stage keep the ranks of session 50).
pub fn life_of(roster: &Roster, slot: u32) -> Option<Life> {
    match roster.role(slot) {
        Role::Idler => Some(match roster.rank(slot) % 3 {
            0 => Life::Hanger,
            1 => Life::Stroller,
            _ => Life::Cycler,
        }),
        _ => None,
    }
}

/// A hanger's level (70-120: "high level bots").
pub fn hanger_level(number: u32) -> u32 {
    70 + (mix(0x4A6 ^ u64::from(number)) % 51) as u32
}

/// The chance in thousandths that a town bot wears fashion: they show off (hunters: 3-60 %).
pub fn fashion_permille(level: u32) -> u32 {
    if level >= 30 { 750 } else { 350 }
}

/// A draw in `lo..=hi` from `seed` and `salt`.
pub(super) fn between(seed: u64, salt: u64, lo: u64, hi: u64) -> u64 {
    lo + mix(seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)) % (hi - lo + 1).max(1)
}

/// What the dressing needs from the host.
pub struct DressCx<'a> {
    /// The server (loopback).
    pub addr: SocketAddr,
    /// The admin token (the grants).
    pub token: &'a str,
}

/// Dresses the bot: the kit of its level (from level 1), its look (the town's chance), a ride from level 20; then puts it all on.
/// Returns the gear pieces and the look pieces it put on.
pub async fn dress(b: &mut Bot, cx: &DressCx<'_>, p: &Personality) -> Result<(u64, u64), BotError> {
    let me = b.me().id_player;
    let name = b.me().name.clone();
    let level = b.fight().vitals.level;
    let job = u32::try_from(b.skills().job).unwrap_or(0);
    let sex = b.config().character.sex;
    let p = Personality { sex, ..*p };
    let (kit, look, ride) = {
        let rows: Vec<&crate::bot::assets::ItemRow> = b.shared.items().collect();
        let kit = super::kit::kit(&rows, &p, job, level, u64::from(me), 1);
        let look = super::fashion::look_at(
            u64::from(me),
            sex,
            level,
            super::fashion::month_now(),
            &|id| b.shared.item(id).is_some(),
            fashion_permille(level),
        );
        // a ride of its level (boards and brooms with a price: the NPC ones), one of its own by its id
        let mut rides: Vec<u32> = rows
            .iter()
            .filter(|r| {
                r.kind2 == flyff_common::defs::itemkind::IK2_RIDING
                    && r.cost != 0
                    && r.cost != u32::MAX
                    && r.limit_level.is_none_or(|l| l <= level)
            })
            .map(|r| r.id)
            .collect();
        rides.sort_unstable();
        let ride = (level >= super::travel::FLIGHT_LEVEL && !rides.is_empty())
            .then(|| rides[(mix(u64::from(me) ^ 0x51DE) % rides.len() as u64) as usize]); // BOUNDS: below the length
        (kit, look, ride)
    };
    let mut pieces = super::kit::missing(b, &kit, job, p.archetype);
    let have: Vec<u32> = b.items.all().map(|it| it.item_id()).collect();
    let want: Vec<u32> = look.iter().copied().filter(|i| !have.contains(i)).collect();
    pieces.extend(super::fashion::pieces(&want, &|id| {
        b.shared.item(id).and_then(|r| r.parts)
    }));
    let mut stacks = Vec::new();
    if let Some(r) = ride
        && super::travel::ride_in_bag(b, level).is_none()
    {
        stacks.push((r, 1));
    }
    if (!pieces.is_empty() || !stacks.is_empty())
        && b.items.empty_slots() >= pieces.len() + stacks.len()
    {
        match super::kit::grant_as(
            cx.addr,
            cx.token,
            me,
            &name,
            &pieces,
            &stacks,
            0,
            "town-look",
            "playerbot: a town bot's gear and look",
        )
        .await
        {
            Ok(()) => {
                let n0 = b.items.all().count();
                let _ = b
                    .wait_until(Duration::from_secs(10), |b| {
                        b.items.all().count() >= n0 + pieces.len().min(1)
                    })
                    .await;
                b.run_frames(60).await?;
            }
            Err(e) => tracing::warn!(target: "playerbots", "{name}: no town look: {e:#}"),
        }
    }
    // the gear first, then the look over it
    let (mut gear_on, mut look_on) = (0u64, 0u64);
    for obj in super::gear::upgrades(b, level, sex, job, p.archetype, &[]) {
        b.equip(obj).await?;
        gear_on += u64::from(b.items.part_of(obj).is_some());
    }
    for item_id in &look {
        let Some(part) = b.shared.item(*item_id).and_then(|r| r.parts) else {
            continue;
        };
        let worn = b
            .items
            .equip_id(part)
            .and_then(|o| b.items.get(o))
            .map(|i| i.item_id());
        if worn == Some(*item_id) {
            continue;
        }
        if let Some(obj) = b
            .items
            .bag()
            .into_iter()
            .find(|(_, it)| it.item_id() == *item_id)
            .map(|(_, it)| it.obj_id())
        {
            b.equip(obj).await?;
            look_on += u64::from(b.items.part_of(obj).is_some());
        }
    }
    Ok((gear_on, look_on))
}

/// Sits down (`MotionReq{OBJMSG_SITDOWN}`) or stands up (`OBJMSG_STANDUP`), and lets the motion play.
pub(super) async fn sit(b: &mut Bot, down: bool) -> Result<(), BotError> {
    b.send(pb::MotionReq {
        obj_msg: if down { 4 } else { 5 },
    });
    b.run_frames(60).await
}

/// Plays on for `d`, or until `stop`. `false` when stopped.
pub(super) async fn wait(b: &mut Bot, d: Duration, stop: &AtomicBool) -> Result<bool, BotError> {
    let until = b.frame() + (d.as_secs_f64() * 60.0) as u64;
    while b.frame() < until {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        b.run_frames(30).await?;
    }
    Ok(!stop.load(Ordering::Relaxed))
}

/// Walks to `p` (clicks on the ground, as a player in town): over the town's roads ([`super::roads`], session 51: the hunters'
/// grid path of session 50 left 7-11 % of the walks between town spots caught on a fence or a corner); without a town, the
/// hunters' way. A stall on the way is no error.
pub(super) async fn walk(b: &mut Bot, town: Option<&Town>, p: Vec3) -> Result<(), BotError> {
    if let Some(t) = town {
        super::roads::walk(b, t, p).await?;
        return Ok(());
    }
    super::brain::approach(b, p).await?;
    match b.walk_to(p, WalkMode::Click, 1.5).await {
        Ok(_) => Ok(()),
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// The era's chat of people standing around (Claude's lines, 2026-12-09; the LLM voice may take over later, `notes/playerbots.md`).
pub const LINES: &[&str] = &[
    "lol",
    "anyone selling boards?",
    "brb",
    "lf party clockworks",
    "who wants to duel",
    "is it just me or is it lagging",
    "omg i got a +6",
    "wtb power dice 10",
    "gl on ur upgrades",
    ":3",
    ">.<",
    "^^",
    "xD",
    "afk 5 min",
    "ty",
    "np",
    "anyone got a rm? need buffs",
    "selling fashion pm me",
    "so many shops today",
    "need 2 more lvls for my 2nd job",
    "dropped a green today",
    "anyone has spare blinkwings",
    "ks everywhere lol",
    "mars mine is so creepy",
    "zzz",
    "haha",
    "back",
    "who is going to the event",
    "my pet is so cute",
    "is the giant aibatt up?",
];

/// Lines with a name in them (another player or bot standing near).
const LINES_TO: &[&str] = &[
    "hey {}",
    "sup {}",
    "{} u still on?",
    "lol {}",
    "{} nice gear",
    "{} wanna party later?",
    "{} how much was ur weapon",
];

/// The answer to a line that named the bot (the user's test of 2026-12-09: two bots talking "like they know each other ...
/// more of this basically is what we're trying to emulate"): by what the line is about, else a plain one. `{}` is the speaker.
pub fn reply_to(text: &str, seed: u64) -> &'static str {
    let t = text.to_ascii_lowercase();
    let pick = |l: &'static [&'static str]| l[(seed % l.len() as u64) as usize]; // BOUNDS: below the length
    if t.contains("party") || t.contains(" pt") {
        pick(&["sure", "maybe later", "k pm me", "after this lol"])
    } else if t.contains("gear") || t.contains("weapon") || t.contains('+') {
        pick(&[
            "ty ^^",
            "lol ty",
            "took forever",
            "ty, 3m",
            "spent all my penya on it",
        ])
    } else if t.contains("still on") || t.contains("there") || t.contains("afk") {
        pick(&["ya", "yep", "ya was afk", "here"])
    } else if t.contains("hey") || t.contains("sup") || t.contains("hi") || t.contains("yo") {
        pick(&["hey {}", "yo", "sup", "hi ^^", "hey"])
    } else if t.contains("lol") || t.contains("haha") || t.contains("xd") {
        pick(&["lol", "what xD", "haha", ":P", "shh"])
    } else {
        pick(&["?", "ya", "hm?", "wat", "lol"])
    }
}

/// The bot's name said as a word in `text` (any case).
fn names(text: &str, name: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case(name))
}

/// What a hanger remembers of its talk: the last line it read, when it last answered whom.
#[derive(Default)]
pub(super) struct Ears {
    heard: u64,
    answered: std::collections::BTreeMap<u32, u64>,
    last: u64,
}

/// Plays on for `d` as [`wait`], and answers a line of the general chat that names it (a player or another bot, near enough to
/// be heard): a few seconds later, at most once in 20 s and once in two minutes per speaker (two bots naming each other would
/// talk forever). `false` when stopped.
pub(super) async fn wait_listening(
    b: &mut Bot,
    d: Duration,
    stop: &AtomicBool,
    ears: &mut Ears,
) -> Result<bool, BotError> {
    let until = b.frame() + (d.as_secs_f64() * 60.0) as u64;
    let me = b.obj_id();
    let name = b.me().name.clone();
    if ears.heard == 0 {
        // what was said before it came is not for it
        ears.heard = b.fight.seq();
    }
    while b.frame() < until {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        b.run_frames(30).await?;
        let now = b.frame();
        let heard: Vec<(u64, u32, String)> = b
            .chat_log()
            .lines
            .iter()
            .filter(|l| l.seq > ears.heard && l.channel == Channel::Ntf && l.obj != me)
            .map(|l| (l.seq, l.obj, l.text.clone()))
            .collect();
        let Some(&(last, _, _)) = heard.last() else {
            continue;
        };
        ears.heard = last;
        let Some((seq, obj, text)) = heard.into_iter().rev().find(|(_, _, t)| names(t, &name))
        else {
            continue;
        };
        if now < ears.last + 20 * 60 || ears.answered.get(&obj).is_some_and(|f| now < f + 120 * 60)
        {
            continue;
        }
        let Some(speaker) = b
            .world()
            .players()
            .find(|e| e.id == obj)
            .map(|e| e.name.clone())
        else {
            continue;
        };
        b.run_frames(between(seq, 11, 90, 240)).await?;
        let line = reply_to(&text, mix(seq ^ u64::from(me))).replace("{}", &speaker);
        b.chat(ChatKind::Say, &line).await?;
        ears.last = b.frame();
        ears.answered.insert(obj, ears.last);
    }
    Ok(!stop.load(Ordering::Relaxed))
}

/// The name of someone standing within 12 m (a player or another bot), by a draw.
fn someone_near(b: &Bot, seed: u64) -> Option<String> {
    let here = b.pos()?;
    let me = b.me().name.clone();
    let names: Vec<String> = b
        .world()
        .players()
        .filter(|e| e.name != me)
        .filter(|e| {
            b.world()
                .pos_of(e.id)
                .is_some_and(|p| (p.x - here.x).hypot(p.z - here.z) <= 12.0)
        })
        .map(|e| e.name.clone())
        .collect();
    (!names.is_empty()).then(|| names[(seed % names.len() as u64) as usize].clone()) // BOUNDS: below the length
}

/// Someone other than the bot stands within `r` of `at`.
fn crowded(b: &Bot, at: Option<Vec3>, r: f32) -> bool {
    let Some(at) = at else { return false };
    let me = b.me().name.clone();
    b.world()
        .players()
        .filter(|e| e.name != me)
        .filter_map(|e| b.world().pos_of(e.id))
        .any(|p| (p.x - at.x).hypot(p.z - at.z) < r)
}

/// The idle spots of `town` within `within` of the bot that nobody stands on (2.5 m), nearest first.
pub(super) fn free_spots(b: &Bot, town: &Town, within: f32) -> Vec<Place> {
    let Some(here) = b.pos() else {
        return Vec::new();
    };
    let mut v: Vec<Place> = town
        .layout
        .idle
        .iter()
        .filter(|p| (p.x - here.x).hypot(p.z - here.z) <= within)
        .filter(|p| !crowded(b, Some(p.pos()), 2.5))
        .copied()
        .collect();
    v.sort_by(|a, c| {
        let d = |p: &Place| (p.x - here.x).hypot(p.z - here.z);
        d(a).total_cmp(&d(c))
    });
    v
}

/// A hanger's life: chats every minute or two, sits down for a while now and then, moves to another spot near by now and then.
pub async fn hang(b: &mut Bot, town: &Town, stop: &AtomicBool) -> Result<(), BotError> {
    let seed = u64::from(b.me().id_player);
    let mut round = 0u64;
    let mut sitting = false;
    let mut ears = Ears::default();
    // someone already stands here (two bots dealt the same spot, the test of 2026-12-09): a free spot near by
    b.run_frames(60).await?;
    tracing::debug!(target: "playerbots", "{} hangs at {:?} (crowded: {})", b.me().name, b.pos(), crowded(b, b.pos(), 1.5));
    if crowded(b, b.pos(), 1.5) {
        // one of the nearest few by its own number, so that two crowded bots do not pick the same
        let near = free_spots(b, town, 25.0);
        if !near.is_empty() {
            let to = near[(seed % near.len().min(5) as u64) as usize]; // BOUNDS: below the length
            walk(b, Some(town), to.pos()).await?;
        }
    }
    // a short pause first, so that hangers logging in together do not speak at once
    if !wait_listening(
        b,
        Duration::from_secs(between(seed, 1, 3, 30)),
        stop,
        &mut ears,
    )
    .await?
    {
        return Ok(());
    }
    // half of them sit down when they arrive (the user: "we need a few more sitting bots")
    if seed.is_multiple_of(2) {
        sit(b, true).await?;
        sitting = true;
    }
    loop {
        round += 1;
        let r = mix(seed ^ round.wrapping_mul(0x2545_F491_4F6C_DD1D));
        // talk
        let line = if r.is_multiple_of(3)
            && let Some(name) = someone_near(b, r >> 8)
        {
            LINES_TO[((r >> 16) % LINES_TO.len() as u64) as usize].replace("{}", &name) // BOUNDS: below the length
        } else {
            LINES[((r >> 16) % LINES.len() as u64) as usize].to_owned() // BOUNDS: below the length
        };
        b.chat(ChatKind::Say, &line).await?;
        // sit, stand or move
        // sitters stay seated for a while (the user: one "was sitting but just started standing all of a sudden"): a sitter
        // stands up one round in twelve, a stander sits down one in three
        match (r >> 24) % 12 {
            0..=3 if !sitting => {
                sit(b, true).await?;
                sitting = true;
            }
            4 if sitting => {
                sit(b, false).await?;
                sitting = false;
            }
            5 if !sitting => {
                // a few steps to another free spot of the town near by
                let near = free_spots(b, town, 20.0);
                if !near.is_empty() {
                    let to = near[((r >> 32) % near.len() as u64) as usize]; // BOUNDS: below the length
                    walk(b, Some(town), to.pos()).await?;
                }
            }
            _ => {}
        }
        if !wait_listening(
            b,
            Duration::from_secs(between(r, 2, 45, 120)),
            stop,
            &mut ears,
        )
        .await?
        {
            return Ok(());
        }
    }
}

/// A stroller's life: walks the town over its roads, stop to stop, and stays a little at each (the user's verdict of
/// 2026-12-10: "few seen moving"; the town should look like people walking between the plaza, the shop street, the bank and
/// the stalls). A stop is a stall (a look at its goods), a shopkeeper, the bank, an idle spot, or a node of the roads across
/// town; now and then a word, now and then a longer stop.
pub async fn stroll(b: &mut Bot, town: &Town, stop: &AtomicBool) -> Result<(), BotError> {
    let seed = u64::from(b.me().id_player) ^ super::friends::now_s();
    let mut ears = Ears::default();
    // strollers logging in together do not all set off at once
    if !wait_listening(
        b,
        Duration::from_secs(between(seed, 1, 1, 12)),
        stop,
        &mut ears,
    )
    .await?
    {
        return Ok(());
    }
    let l = &town.layout;
    let mut round = 0u64;
    loop {
        round += 1;
        let r = mix(seed ^ round.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let pick = |v: &[Place], salt: u64| -> Option<Place> {
            (!v.is_empty()).then(|| v[((r >> salt) % v.len() as u64) as usize]) // BOUNDS: below the length
        };
        let mut vendor = None;
        let to_stall = r % 10 <= 3;
        let goal: Option<Vec3> = match r % 10 {
            0..=3 => {
                // a stall in view, else a stall spot of the town
                let stalls = b.vendors_in_view();
                if stalls.is_empty() {
                    pick(&l.stalls, 8).map(|p| p.pos())
                } else {
                    let (v, _) = &stalls[((r >> 8) % stalls.len() as u64) as usize]; // BOUNDS: below the length
                    vendor = Some(*v);
                    b.world().pos_of(*v)
                }
            }
            4 | 5 => pick(&l.shops, 8).map(|p| p.pos()),
            6 => pick(&l.bank, 8).map(|p| p.pos()),
            7 => pick(&l.idle, 8).map(|p| p.pos()),
            _ => {
                // somewhere across town: a node of the roads 30-90 m away
                let here = b.pos();
                let far: Vec<Place> = l
                    .roads
                    .iter()
                    .filter(|n| {
                        here.is_some_and(|h| {
                            (n.x - h.x).hypot(n.z - h.z) >= 30.0
                                && (n.x - h.x).hypot(n.z - h.z) <= 90.0
                        })
                    })
                    .map(|n| Place {
                        x: n.x,
                        y: n.y,
                        z: n.z,
                    })
                    .collect();
                pick(&far, 8).map(|p| p.pos())
            }
        };
        if let Some(goal) = goal {
            // before a stall, not on it
            let got =
                super::roads::walk_near(b, town, goal, if to_stall { 1.5 } else { 0.0 }).await?;
            tracing::debug!(target: "playerbots", "{} strolls to {goal:?}: {}", b.me().name, if got { "there" } else { "not there" });
        }
        if let Some(v) = vendor
            && b.vendor_visit(v).await?.is_some()
        {
            let _ = wait(b, Duration::from_secs(between(r, 5, 5, 15)), stop).await?;
            b.vendor_leave(v).await?;
        }
        // a word one stop in six
        if (r >> 20).is_multiple_of(6) {
            let line = if let Some(name) = someone_near(b, r >> 28) {
                LINES_TO[((r >> 36) % LINES_TO.len() as u64) as usize].replace("{}", &name) // BOUNDS: below the length
            } else {
                LINES[((r >> 36) % LINES.len() as u64) as usize].to_owned() // BOUNDS: below the length
            };
            b.chat(ChatKind::Say, &line).await?;
        }
        // a short stop, now and then a long one
        let pause = if (r >> 44).is_multiple_of(8) {
            between(r, 12, 30, 70)
        } else {
            between(r, 13, 3, 14)
        };
        if !wait_listening(b, Duration::from_secs(pause), stop, &mut ears).await? {
            return Ok(());
        }
    }
}

/// The stages of a cycler's visit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// At the banker.
    Bank,
    /// Around the shopkeepers and stalls.
    Shop,
    /// Flies off and logs out.
    Leave,
}

/// Where a cycler starts its visit: at the bank, except at its first login after a start of the server, when the cyclers are spread
/// over the stages by their number (the user: "several bots all at different stages so they dont clash").
pub fn first_stage(number: u32, fresh: bool) -> Stage {
    if !fresh {
        return Stage::Bank;
    }
    // the cyclers are every third idler (ranks 2, 5, 8 ..., [`life_of`]): spread by their number over three
    match (number / 3) % 3 {
        0 => Stage::Bank,
        1 => Stage::Shop,
        _ => Stage::Leave,
    }
}

/// A cycler's visit: the stages from `stage`, then out of sight for a few minutes (it comes back to an idle spot of its town).
/// Returns when it has logged itself out or is stopped.
pub async fn cycle(
    b: &mut Bot,
    town: &Town,
    g: &Gate,
    mut stage: Stage,
    stop: &AtomicBool,
) -> Result<(), BotError> {
    let seed = u64::from(b.me().id_player) ^ super::friends::now_s();
    loop {
        match stage {
            Stage::Bank => {
                let bank = nearest(&town.layout.bank, b.pos());
                if let Some(p) = bank {
                    walk(b, Some(town), p.pos()).await?;
                }
                if !wait(b, Duration::from_secs(between(seed, 3, 60, 120)), stop).await? {
                    return Ok(());
                }
                stage = Stage::Shop;
            }
            Stage::Shop => {
                // four to six stops: shopkeepers and stalls in view, about five minutes in all
                let stops = between(seed, 4, 4, 6);
                for k in 0..stops {
                    let r = mix(seed ^ (k + 100).wrapping_mul(0x9E37));
                    let stalls = b.vendors_in_view();
                    if r.is_multiple_of(2) && !stalls.is_empty() {
                        let (vendor, _) = &stalls[((r >> 8) % stalls.len() as u64) as usize]; // BOUNDS: below the length
                        let vendor = *vendor;
                        if let Some(p) = b.world().pos_of(vendor) {
                            super::roads::walk_near(b, town, p, 1.5).await?;
                            // a look at the goods
                            if b.vendor_visit(vendor).await?.is_some() {
                                let _ = wait(b, Duration::from_secs(between(r, 5, 8, 20)), stop)
                                    .await?;
                                b.vendor_leave(vendor).await?;
                            }
                        }
                    } else if !town.layout.shops.is_empty() {
                        let p =
                            town.layout.shops[((r >> 8) % town.layout.shops.len() as u64) as usize]; // BOUNDS: below the length
                        walk(b, Some(town), p.pos()).await?;
                    }
                    // a short look round before the next (the user, 2026-12-10: few seen moving)
                    if !wait(b, Duration::from_secs(between(r, 6, 10, 25)), stop).await? {
                        return Ok(());
                    }
                }
                stage = Stage::Leave;
            }
            Stage::Leave => {
                leave(b, seed, stop).await?;
                // out of sight for a few minutes, then back into its town as a new visit
                let back = super::friends::now_s() + between(seed, 7, 180, 600);
                g.off_until.store(back, Ordering::Relaxed);
                let k = (mix(seed ^ 0xA11) % town.layout.idle.len().max(1) as u64) as usize;
                if let Some(p) = town.layout.idle.get(k) {
                    g.set_spot(super::gate::Spot {
                        world: town.world,
                        x: p.x,
                        z: p.z,
                    });
                    g.home_pending.store(true, Ordering::Relaxed);
                }
                g.want.store(false, Ordering::Relaxed);
                g.stop.store(true, Ordering::Relaxed);
                return Ok(());
            }
        }
    }
}

/// The nearest of `places` to `from`.
fn nearest(places: &[Place], from: Option<Vec3>) -> Option<Place> {
    let from = from?;
    places
        .iter()
        .min_by(|a, b| {
            let d = |p: &Place| (p.x - from.x).hypot(p.z - from.z);
            d(a).total_cmp(&d(b))
        })
        .copied()
}

/// Flies off (a ride from level 20: up and away for about half a minute), else walks off a little.
pub(super) async fn leave(b: &mut Bot, seed: u64, stop: &AtomicBool) -> Result<(), BotError> {
    let level = b.fight().vitals.level;
    let Some(here) = b.pos() else { return Ok(()) };
    let angle = (mix(seed ^ 0xF1) % 3600) as f32 / 3600.0 * std::f32::consts::TAU;
    if let Some(ride) = super::travel::ride_in_bag(b, level) {
        match b.take_off(ride).await {
            Ok(()) => {
                let to = Vec3::new(
                    here.x + angle.cos() * 400.0,
                    here.y + 60.0,
                    here.z + angle.sin() * 400.0,
                );
                if !stop.load(Ordering::Relaxed) {
                    let _ = b.fly_to(to, 5.0, false, Duration::from_secs(30)).await;
                }
                return Ok(());
            }
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
            Err(e) => return Err(e),
        }
    }
    walk(
        b,
        None,
        Vec3::new(
            here.x + angle.cos() * 30.0,
            here.y,
            here.z + angle.sin() * 30.0,
        ),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_lines_get_answers_by_what_they_say() {
        assert!(names("lol Shadowz", "shadowz"));
        assert!(names("Shadowz u still on?", "Shadowz"));
        assert!(!names("Shadowzz hi", "Shadowz"));
        for seed in 0..20 {
            assert!(
                ["sure", "maybe later", "k pm me", "after this lol"]
                    .contains(&reply_to("Kuro wanna party later?", seed))
            );
            assert!(
                ["ya", "yep", "ya was afk", "here"].contains(&reply_to("Kuro u still on?", seed))
            );
        }
        for l in LINES_TO {
            assert!(!reply_to(&l.replace("{}", "Kuro"), 3).is_empty());
        }
    }
}
