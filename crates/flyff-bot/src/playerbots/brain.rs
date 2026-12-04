//! The grinding brain, the first strategy of the playerbots (`Documents/Flyff/notes/playerbots.md`).
//!
//! Shaped like AzerothCore's playerbots in small: each round the triggers are checked in the order of their relevance, and the action of
//! the first that fires runs to its end (revive when dead, fight back when hit, spend stat points, rest, loot, attack a monster of a
//! fitting level, walk to a known hunting ground, explore). The bot plays as a player does, through the protocol and without GM rights.

use super::names::{Kind, Personality};
use crate::bot::actions::combat::{AttackOpts, MonsterView, ReviveKind, dist, monsters_in_view};
use crate::bot::{Bot, BotError, BotErrorKind, WalkMode};
use flyff_proto::pb;
use flyff_sim::num::Vec3;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// The side of one cell of the hunting map, metres.
const CELL_M: f32 = 48.0;
/// Monsters further than this are not attacked from where the bot stands (it walks to their ground instead).
const ENGAGE_M: f32 = 70.0;
/// Monster levels above this are not real (the data's `-1` of town critters and props reads as `u32::MAX`).
const MAX_LEVEL: u32 = 200;

/// A monster a bot can hunt at all.
fn huntable(m: &MonsterView) -> bool {
    m.killable && !m.flying && (1..=MAX_LEVEL).contains(&m.level)
}

/// What one cell of the map has shown.
#[derive(Clone, Copy, Debug)]
struct Cell {
    min_level: u32,
    max_level: u32,
    seen: u32,
}

/// Where monsters of which level live: filled by every bot from what it sees, read by all (the knowledge of the players of a server).
#[derive(Default)]
pub struct HuntingMap {
    cells: Mutex<HashMap<(u32, i32, i32), Cell>>,
}

fn cell_of(p: Vec3) -> (i32, i32) {
    ((p.x / CELL_M).floor() as i32, (p.z / CELL_M).floor() as i32)
}

impl HuntingMap {
    /// Records the monsters a bot sees in `world`.
    pub fn note(&self, world: u32, seen: &[MonsterView]) {
        let Ok(mut cells) = self.cells.lock() else {
            return;
        };
        for m in seen.iter().filter(|m| huntable(m)) {
            let (cx, cz) = cell_of(m.pos);
            let c = cells.entry((world, cx, cz)).or_insert(Cell {
                min_level: m.level,
                max_level: m.level,
                seen: 0,
            });
            c.min_level = c.min_level.min(m.level);
            c.max_level = c.max_level.max(m.level);
            c.seen = c.seen.saturating_add(1);
        }
    }

    /// The centre of the nearest known cell of `world` whose monsters fit `level` (none above `level + margin`, the strongest at most
    /// five below), other than the bot's own cell and the cells in `avoid` (centres the bot could not reach).
    pub fn ground_for(
        &self,
        world: u32,
        from: Vec3,
        level: u32,
        margin: u32,
        avoid: &[Vec3],
    ) -> Option<Vec3> {
        let cells = self.cells.lock().ok()?;
        let here = cell_of(from);
        cells
            .iter()
            .filter(|((w, cx, cz), c)| {
                *w == world
                    && (*cx, *cz) != here
                    && c.max_level <= level + margin
                    && c.max_level + 5 >= level
            })
            .map(|((_, cx, cz), _)| {
                Vec3::new(
                    (*cx as f32 + 0.5) * CELL_M,
                    from.y,
                    (*cz as f32 + 0.5) * CELL_M,
                )
            })
            .filter(|c| !avoid.iter().any(|a| dist(*a, *c) < 1.0))
            .min_by(|a, b| dist(from, *a).total_cmp(&dist(from, *b)))
    }

    /// Cells known.
    pub fn len(&self) -> usize {
        self.cells.lock().map_or(0, |c| c.len())
    }

    /// No cell known yet.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Which bot goes for which monster: a second bot leaves it alone (players of a server do not gang up on one Aibatt).
#[derive(Default)]
pub struct Claims {
    by_monster: Mutex<HashMap<u32, (u32, std::time::Instant)>>,
}

/// A claim older than this is void (the bot died, logged out, or the fight ended without a release).
const CLAIM_TTL: Duration = Duration::from_secs(60);

impl Claims {
    /// Claims `monster` for bot `me`; `false` when another bot has a fresh claim on it.
    pub fn take(&self, monster: u32, me: u32) -> bool {
        let Ok(mut m) = self.by_monster.lock() else {
            return true;
        };
        if m.len() > 4096 {
            m.retain(|_, (_, at)| at.elapsed() < CLAIM_TTL);
        }
        match m.get(&monster) {
            Some((other, at)) if *other != me && at.elapsed() < CLAIM_TTL => false,
            _ => {
                m.insert(monster, (me, std::time::Instant::now()));
                true
            }
        }
    }

    /// Another bot has a fresh claim on `monster`.
    pub fn taken_by_other(&self, monster: u32, me: u32) -> bool {
        self.by_monster.lock().is_ok_and(|m| {
            m.get(&monster)
                .is_some_and(|(o, at)| *o != me && at.elapsed() < CLAIM_TTL)
        })
    }

    /// Ends bot `me`'s claim on `monster`.
    pub fn release(&self, monster: u32, me: u32) {
        if let Ok(mut m) = self.by_monster.lock()
            && m.get(&monster).is_some_and(|(o, _)| *o == me)
        {
            m.remove(&monster);
        }
    }
}

/// Frames during which a hit between others marks a monster as somebody else's fight (10 s).
const OTHERS_FIGHT_FRAMES: u64 = 600;

/// Somebody else fights `monster`: another player hit it, or it hit another player, within the last ten seconds.
fn fought_by_other(b: &Bot, monster: u32) -> bool {
    let now = b.frame();
    let me = b.obj_id();
    let recent = |f: u64| f + OTHERS_FIGHT_FRAMES > now;
    let f = &b.fight().others;
    f.get(&monster)
        .is_some_and(|(a, at)| *a != me && recent(*at))
        || f.iter()
            .any(|(d, (a, at))| *a == monster && *d != me && recent(*at))
}

/// Gets the bot to where it can run at `target` in a straight line: `Ok(true)` at once when the line is clear, else after walking a
/// path around what is in the way (a fence between the bot and a monster it sees through it); `Ok(false)` when there is no way or
/// the walk stalled. The fight's follow runs straight at its target, so without this a monster behind the town fence pressed the
/// bot against the fence (the user's third look, 2026-12-04).
pub async fn approach(b: &mut Bot, target: Vec3) -> Result<bool, BotError> {
    approach_logged(b, target, None).await
}

async fn approach_logged(
    b: &mut Bot,
    target: Vec3,
    log: Option<(&BrainStats, u32)>,
) -> Result<bool, BotError> {
    let Some(here) = b.pos() else {
        return Ok(false);
    };
    if super::path::line_clear(&b.world().sim, here, target) {
        return Ok(true);
    }
    let Some(pts) = super::path::find_path(&b.world().sim, here, target) else {
        return Ok(false);
    };
    // the last point is the target itself: the follow takes over once the line is clear
    for wp in pts.iter().take(pts.len().saturating_sub(1)) {
        // close to the point: a metre beside it, the line to the target may be blocked again
        match b.walk_via(*wp, WalkMode::Click, 0.6).await {
            Ok(_) => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
                if let (Some((stats, me)), Some(at)) = (log, b.pos()) {
                    stats.stuck(Stuck {
                        bot: me,
                        kind: StuckKind::Approach,
                        at,
                        goal: *wp,
                        blocked: !super::path::line_clear(&b.world().sim, at, *wp),
                    });
                }
                return Ok(false);
            }
            Err(e) => return Err(e),
        }
        if let Some(at) = b.pos()
            && super::path::line_clear(&b.world().sim, at, target)
        {
            return Ok(true);
        }
    }
    // the way is walked: the fight's follow takes over (a hand's breadth beside a waypoint the line can graze an obstacle; a real
    // block is caught by the fight's own give-up)
    Ok(true)
}

/// Counters of all bots of a host.
#[derive(Default, Debug)]
pub struct BrainStats {
    /// Monsters killed.
    pub kills: AtomicU64,
    /// Deaths.
    pub deaths: AtomicU64,
    /// Levels gained.
    pub levels: AtomicU64,
    /// Stat points spent.
    pub stat_points: AtomicU64,
    /// Walks that ended against an obstacle.
    pub stuck_walks: AtomicU64,
    /// Goals the pathfinder found no way to.
    pub no_path: AtomicU64,
    /// Fights given up because the bot came no closer to its target.
    pub stuck_fights: AtomicU64,
    /// The last stuck events (at most [`STUCK_LOG`]): where the bots stop, for finding the spots (session 30).
    pub stuck_log: Mutex<Vec<Stuck>>,
}

/// The most stuck events kept.
pub const STUCK_LOG: usize = 512;

/// What stopped a bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StuckKind {
    /// A walk to a hunting ground or an explore goal.
    Walk,
    /// A waypoint of the way around an obstacle to a monster.
    Approach,
    /// The fight's follow came no closer to the monster.
    Fight,
}

/// One stuck event.
#[derive(Clone, Copy, Debug)]
pub struct Stuck {
    /// The bot's index in the host.
    pub bot: u32,
    /// What it was doing.
    pub kind: StuckKind,
    /// Where the bot stopped.
    pub at: Vec3,
    /// Where it wanted to go.
    pub goal: Vec3,
    /// The straight line from `at` to `goal` is blocked (`path::line_clear`).
    pub blocked: bool,
}

impl BrainStats {
    fn stuck(&self, e: Stuck) {
        tracing::debug!(target: "playerbots", "bot {} stuck ({:?}) at ({:.1}, {:.1}) going to ({:.1}, {:.1})", e.bot, e.kind, e.at.x, e.at.z, e.goal.x, e.goal.z);
        if let Ok(mut log) = self.stuck_log.lock() {
            if log.len() >= STUCK_LOG {
                log.remove(0);
            }
            log.push(e);
        }
    }
}

fn bump(c: &AtomicU64) {
    c.fetch_add(1, Ordering::Relaxed);
}

/// A small generator of the bot's own (wander directions).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = super::names::mix(self.0);
        self.0
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn world_id(b: &Bot) -> u32 {
    b.world().world.as_ref().map_or(0, |w| w.id)
}

/// The stat that gets the next point: the one furthest below its share of the build (`100` STR .. `103` INT).
fn next_stat(p: &Personality, spent: &[u32; 4]) -> i32 {
    let total: u32 = spent.iter().sum::<u32>() + 1;
    let weight: u32 = p.build.iter().sum::<u32>().max(1);
    let mut best = (0usize, f32::MIN);
    for (i, w) in p.build.iter().enumerate() {
        let want = *w as f32 / weight as f32 * total as f32;
        let gap = want - spent.get(i).copied().unwrap_or(0) as f32;
        if gap > best.1 {
            best = (i, gap);
        }
    }
    100 + best.0 as i32 // BOUNDS: below 4
}

/// Plays until `stop` is set or the connection fails. Only an error that ends the session is returned.
#[allow(clippy::too_many_arguments)]
pub async fn grind(
    b: &mut Bot,
    me: u32,
    p: Personality,
    map: &HuntingMap,
    claims: &Claims,
    stats: &BrainStats,
    stop: &AtomicBool,
    on_level: &(dyn Fn(u32) + Sync),
) -> Result<(), BotError> {
    let mut dice = Dice(super::names::mix(0x6121D ^ u64::from(me)));
    let mut spent = [0u32; 4];
    let mut level = b.fight().vitals.level;
    on_level(level);
    let mut answered_hits = b.fight().seq();
    let mut unreachable: Vec<u32> = Vec::new();
    // monsters the pathfinder found no way to, and until which frame they are left alone (a kill does not clear these)
    let mut no_way: Vec<(u32, u64)> = Vec::new();
    // drops the bot went for and did not get (another's loot rights, out of reach): never again
    let mut skip_items: Vec<u32> = Vec::new();
    // hunting grounds the bot ran against a wall for three times, and until which frame they are left alone
    let mut blocked: Vec<(Vec3, u64)> = Vec::new();
    let mut stuck_on: Option<(Vec3, u32)> = None;
    while !stop.load(Ordering::Relaxed) {
        // what the bot sees goes on the shared map
        let seen = monsters_in_view(b);
        map.note(world_id(b), &seen);
        let v = b.fight().vitals.clone();
        if v.level > level {
            stats
                .levels
                .fetch_add(u64::from(v.level - level), Ordering::Relaxed);
            level = v.level;
            on_level(level);
        }

        // 1. dead: back to the lodestar
        if v.dead {
            bump(&stats.deaths);
            b.run_frames(60 * 3).await?;
            b.revive(ReviveKind::Lodestar).await?;
            b.wait_until(Duration::from_secs(60), Bot::world_ready)
                .await?;
            unreachable.clear();
            continue;
        }

        // 2. hit by something: fight back (an aggressive monster)
        let attacker = b
            .fight()
            .taken
            .iter()
            .rev()
            .find(|h| h.seq > answered_hits)
            .map(|h| h.attacker);
        answered_hits = b.fight().seq();
        if let Some(a) = attacker
            && let Some(m) = seen.iter().find(|m| m.id == a)
        {
            fight(b, m, &p, stats, me).await?;
            continue;
        }

        // 3. stat points
        if v.gp > 0 {
            let stat = next_stat(&p, &spent);
            b.send(pb::IncStatLevel { stat_id: stat });
            if let Some(s) = spent.get_mut((stat - 100) as usize) {
                *s += 1;
            }
            bump(&stats.stat_points);
            b.run_frames(10).await?;
            continue;
        }

        // 4. rest when hurt
        let hp_max = v.hp_max_seen.max(1);
        if v.hp
            .is_some_and(|h| (h as f32) < p.rest_below * hp_max as f32)
        {
            let full = (hp_max as f32 * 0.9) as i32;
            b.rest_until_hp(full, Duration::from_secs(90)).await?;
            continue;
        }

        // 5. loot what lies close
        let items: Vec<_> = b
            .ground_items_within(6.0)
            .into_iter()
            .filter(|(id, _)| !skip_items.contains(id))
            .take(3)
            .collect();
        if !items.is_empty() {
            let r = b.pick_up(&items).await?;
            skip_items.extend(r.picks.iter().filter(|p| !p.picked).map(|p| p.obj));
            if skip_items.len() > 64 {
                skip_items.drain(..32);
            }
            continue;
        }

        // 6. a monster that fits, close by
        let now = b.frame();
        no_way.retain(|(_, until)| *until > now);
        let fits = |m: &&MonsterView| {
            huntable(m)
                && m.dist < ENGAGE_M
                && m.level <= level + p.level_margin
                && !unreachable.contains(&m.id)
                && !no_way.iter().any(|(id, _)| *id == m.id)
                // one bot per monster, and not another player's fight
                && !claims.taken_by_other(m.id, me)
                && !fought_by_other(b, m.id)
                // a noob takes anything; the others skip what gives no EXP any more
                && (p.kind == Kind::Noob || m.level + 6 >= level)
        };
        if let Some(m) = seen.iter().find(fits) {
            if !claims.take(m.id, me) {
                continue;
            }
            // seen through a fence: around it first, or not at all
            if !approach_logged(b, m.pos, Some((stats, me))).await? {
                claims.release(m.id, me);
                no_way.push((m.id, b.frame() + 60 * 60));
                stats.no_path.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let out = fight(b, m, &p, stats, me).await?;
            claims.release(m.id, me);
            if out {
                unreachable.clear();
            } else {
                unreachable.push(m.id);
            }
            continue;
        }

        // 7. a known hunting ground of the right level, else explore
        let Some(here) = b.pos() else {
            b.run_frames(30).await?;
            continue;
        };
        let now = b.frame();
        blocked.retain(|(_, until)| *until > now);
        let avoid: Vec<Vec3> = blocked.iter().map(|(c, _)| *c).collect();
        let ground = map
            .ground_for(world_id(b), here, level, p.level_margin, &avoid)
            .filter(|g| dist(here, *g) > CELL_M * 0.5 && dice.unit() > 0.15);
        let goal = match ground {
            Some(g) => {
                // at most 60 m per walk: monsters met on the way are fought
                let d = dist(here, g);
                let k = (60.0 / d).min(1.0);
                Vec3::new(
                    here.x + (g.x - here.x) * k,
                    here.y,
                    here.z + (g.z - here.z) * k,
                )
            }
            _ => {
                let a = dice.unit() * std::f32::consts::TAU;
                let r = 20.0 + dice.unit() * 30.0;
                Vec3::new(here.x + a.cos() * r, here.y, here.z + a.sin() * r)
            }
        };
        // a fence or a house in the way: a path around it (none: the ground is left alone for a while)
        let route = super::path::find_path(&b.world().sim, here, goal);
        let walked = match route {
            Some(pts) if pts.len() > 1 => {
                let (last, via) = pts.split_last().map_or((goal, &[][..]), |(l, v)| (*l, v));
                let mut r = Ok(());
                for wp in via {
                    if let Err(e) = b.walk_via(*wp, WalkMode::Click, 1.5).await {
                        r = Err(e);
                        break;
                    }
                }
                match r {
                    Ok(()) => b.walk_to(last, WalkMode::Click, 2.0).await,
                    Err(e) => Err(e),
                }
            }
            Some(_) => b.walk_to(goal, WalkMode::Click, 2.0).await,
            // no way found: the ground is left alone for a while, and the bot walks straight anyway. The pathfinder only
            // advises: on a spot it misreads (inside the footprint of an object, session 31) it finds no step at all, and
            // a bot that waited for it stood there for good, at every login again. The mover decides; a wall ends the walk
            // as a stuck walk, and the step aside below takes over.
            None => {
                if let Some(g) = ground {
                    blocked.push((g, b.frame() + 5 * 60 * 60));
                }
                stats.no_path.fetch_add(1, Ordering::Relaxed);
                b.walk_to(goal, WalkMode::Click, 2.0).await
            }
        };
        match walked {
            Ok(_) => stuck_on = None,
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
                bump(&stats.stuck_walks);
                if let Some(at) = b.pos() {
                    stats.stuck(Stuck {
                        bot: me,
                        kind: StuckKind::Walk,
                        at,
                        goal,
                        blocked: !super::path::line_clear(&b.world().sim, at, goal),
                    });
                }
                // against a wall or fence: after three times the ground is left alone for five minutes
                if let Some(g) = ground {
                    let n = match stuck_on {
                        Some((s, n)) if dist(s, g) < 1.0 => n + 1,
                        _ => 1,
                    };
                    stuck_on = Some((g, n));
                    if n >= 3 {
                        blocked.push((g, b.frame() + 5 * 60 * 60));
                        stuck_on = None;
                    }
                }
                // step aside, as a player does: to the left or right of the way, a little back
                if let Some(at) = b.pos() {
                    let ahead = (goal.z - at.z).atan2(goal.x - at.x);
                    let side = if dice.next().is_multiple_of(2) {
                        1.0
                    } else {
                        -1.0
                    };
                    let a = ahead + side * (1.6 + dice.unit() * 0.8);
                    let r = 10.0 + dice.unit() * 10.0;
                    let aside = Vec3::new(at.x + a.cos() * r, at.y, at.z + a.sin() * r);
                    match b.walk_to(aside, WalkMode::Click, 2.0).await {
                        Ok(_) => {}
                        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                        Err(e) => return Err(e),
                    }
                }
            }
            Err(e) => return Err(e),
        }
        b.run_frames(10 + dice.next() % 50).await?;
    }
    Ok(())
}

/// One fight; `true` when the monster died.
async fn fight(
    b: &mut Bot,
    m: &MonsterView,
    p: &Personality,
    stats: &BrainStats,
    me: u32,
) -> Result<bool, BotError> {
    let mut opts = AttackOpts::melee();
    opts.within = Duration::from_secs(60);
    let hp_max = b.fight().vitals.hp_max_seen.max(1);
    // a pro breaks off a fight that goes badly; a noob fights on
    if p.kind != Kind::Noob {
        opts.stop_at_hp = Some((hp_max as f32 * p.rest_below * 0.5) as i32);
    }
    let out = b.attack_until_dead(m.id, m.pos, opts).await?;
    if out.stuck {
        bump(&stats.stuck_fights);
        if let Some(at) = b.pos() {
            stats.stuck(Stuck {
                bot: me,
                kind: StuckKind::Fight,
                at,
                goal: out.last_pos,
                blocked: !super::path::line_clear(&b.world().sim, at, out.last_pos),
            });
        }
    }
    if out.killed {
        bump(&stats.kills); // the drop is there at once: the loot trigger of the next round takes it
    }
    Ok(out.killed || out.killed_by_other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bot_per_monster() {
        let c = Claims::default();
        assert!(c.take(7, 1));
        assert!(c.take(7, 1), "the claimer may claim again");
        assert!(!c.take(7, 2), "a second bot is refused");
        assert!(c.taken_by_other(7, 2));
        assert!(!c.taken_by_other(7, 1));
        c.release(7, 2); // not its claim
        assert!(c.taken_by_other(7, 2));
        c.release(7, 1);
        assert!(c.take(7, 2));
    }
}
