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
pub async fn grind(
    b: &mut Bot,
    me: u32,
    p: Personality,
    map: &HuntingMap,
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
            fight(b, m, &p, stats).await?;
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
        let fits = |m: &&MonsterView| {
            huntable(m)
                && m.dist < ENGAGE_M
                && m.level <= level + p.level_margin
                && !unreachable.contains(&m.id)
                // a noob takes anything; the others skip what gives no EXP any more
                && (p.kind == Kind::Noob || m.level + 6 >= level)
        };
        if let Some(m) = seen.iter().find(fits) {
            let out = fight(b, m, &p, stats).await?;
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
        match b.walk_to(goal, WalkMode::Click, 2.0).await {
            Ok(_) => stuck_on = None,
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
                bump(&stats.stuck_walks);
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
                    let side = if dice.next().is_multiple_of(2) { 1.0 } else { -1.0 };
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
) -> Result<bool, BotError> {
    let mut opts = AttackOpts::melee();
    opts.within = Duration::from_secs(60);
    let hp_max = b.fight().vitals.hp_max_seen.max(1);
    // a pro breaks off a fight that goes badly; a noob fights on
    if p.kind != Kind::Noob {
        opts.stop_at_hp = Some((hp_max as f32 * p.rest_below * 0.5) as i32);
    }
    let out = b.attack_until_dead(m.id, m.pos, opts).await?;
    if out.killed {
        bump(&stats.kills);
        // the drop lands a moment after the death
        b.run_frames(30).await?;
    }
    Ok(out.killed || out.killed_by_other)
}
