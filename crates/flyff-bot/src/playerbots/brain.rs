//! The grinding brain, the first strategy of the playerbots (`Documents/Flyff/notes/playerbots.md`).
//!
//! Shaped like AzerothCore's playerbots in small: each round the triggers are checked in the order of their relevance, and the action of
//! the first that fires runs to its end (revive when dead, fight back when hit, loot, put on better gear, spend stat points, heal or rest, attack a monster of a
//! fitting level, walk to its hunting ground, explore). The bot plays as a player does, through the protocol and without GM rights.
//!
//! Where it hunts comes from the server's [`HuntingTable`] (the spawn data: which monster of which level lives where): the bot takes a
//! ground of its level on its own continent, spreads out from other bots, walks there in legs and roams inside it. Bosses (giants and
//! the like) are left alone: never attacked, monsters beside one are skipped, and a boss that comes close or hits the bot is run from.
//! Without a table (a test) the shared [`HuntingMap`] of what the bots have seen is the guide.

use super::hunting::{GroundUse, HuntingTable, Want, is_boss_class, is_left_alone_class};
use super::names::{Archetype, Kind, Personality};
use crate::bot::actions::combat::{MonsterView, ReviveKind, dist, monsters_in_view};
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

/// A monster a bot can hunt at all (not a boss: their fights come later; not a collector's catcher).
pub(super) fn huntable(m: &MonsterView) -> bool {
    m.killable
        && !m.flying
        && (1..=MAX_LEVEL).contains(&m.level)
        && !is_boss_class(m.class)
        && !is_left_alone_class(m.class)
}

/// A boss closer than this makes the bot run (a giant is always hostile, and one hit of it is more than a bot of its ground has).
const FLEE_M: f32 = 30.0;
/// How far the bot runs from a boss.
const FLEE_RUN_M: f32 = 45.0;
/// Monsters this close to a boss are not attacked (the boss joins the fight).
const BOSS_KEEP_M: f32 = 25.0;
/// Inside its ground (widened by this) the bot roams it instead of walking to its centre.
const IN_GROUND_M: f32 = 8.0;
/// On the way to its ground the bot attacks only monsters this close.
const TRAVEL_ENGAGE_M: f32 = 20.0;
/// A monster this many levels beyond the bot's margin that hits it makes it run (as a boss does).
const TOO_STRONG: u32 = 4;
/// The bag is looked at for better gear this often (10 s).
const GEAR_EVERY_FRAMES: u64 = 600;
/// The most heals one fight takes (a fight that needs more is lost anyway).
const MAX_MEALS_PER_FIGHT: u32 = 5;
/// Out of a fight the bot eats only while it has more heals than this; the rest is kept for fights.
const KEEP_HEALS: i64 = 10;
/// How long a dead bot waits for a Resurrection before it revives at the lodestar (10 s, the user, 2026-12-05).
const REVIVE_WAIT_FRAMES: u64 = 60 * 10;
/// How often the bot asks itself whether a shop visit is due (30 s).
const SHOP_LOOK_FRAMES: u64 = 60 * 30;
/// After a flight to another continent that failed (no penya for the wing, no shop), the next try (10 minutes).
const TRAVEL_RETRY_FRAMES: u64 = 60 * 60 * 10;
/// How often a bot looks whether its ground is over its capacity ([`HuntingTable::make_room`]; 30 s).
const CROWD_LOOK_FRAMES: u64 = 60 * 30;

/// One flight of the travel log: the frame, the bot's level, where to, and why not when it failed.
pub type Flight = (u64, u32, String, Option<String>);

/// What the brains of one host share.
pub struct Wits<'a> {
    /// What the bots have seen.
    pub map: &'a HuntingMap,
    /// Which bot goes for which monster.
    pub claims: &'a Claims,
    /// The counters.
    pub stats: &'a BrainStats,
    /// Where which monsters live (empty: the map alone guides).
    pub table: &'a HuntingTable,
    /// How many bots hunt on each ground.
    pub crowd: &'a GroundUse,
    /// A vagrant at the first job level hands back to the host ([`GrindEnd::JobChange`]); else it grinds on as a vagrant.
    pub job_changes: bool,
    /// The shop visits ([`super::shop`]); `None`: the bot never shops.
    pub shops: Option<&'a super::shop::ShopAccess>,
    /// The invite rules of the level bands ([`super::band::answer`]); `None`: every invitation is accepted as it comes.
    pub party_rules: Option<super::band::PartyRules<'a>>,
    /// `bots.kit_level`: from this level the bot is granted its kit ([`super::kit`]; 0: never). Needs [`Wits::shops`] (the admin).
    pub kit_level: u32,
    /// `bots.fashion`: the bot wears its look ([`super::fashion`]). Needs [`Wits::shops`] (the admin).
    pub fashion: bool,
    /// `bots.party_chatter`: how often a bot says its canned party lines, in percent of their chances ([`super::lines`]; 0:
    /// never, 100: as built, up to 500). A later LLM voice may take their place.
    pub party_chatter: u32,
    /// The bot's own gate in the host (the GM's `/bot summon`, [`super::desk`]); `None` in tests without a host.
    pub gate: Option<&'a super::gate::Gate>,
}

/// What one bot's fights sent and what landed ([`BrainStats::tally`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Its archetype.
    pub archetype: Option<Archetype>,
    /// Its job and level at its last fight.
    pub job: u32,
    /// Its level at its last fight.
    pub level: u32,
    /// Fights begun.
    pub fights: u64,
    /// Fights that ended in its kill.
    pub kills: u64,
    /// Fights that ended stuck or timed out.
    pub failed: u64,
    /// Swings sent.
    pub swings: u64,
    /// Skill casts sent.
    pub casts: u64,
    /// Hits it dealt that the server resolved (`Damage` with the bot as the attacker), misses included.
    pub hits: u64,
    /// ... of those, misses (damage 0).
    pub misses: u64,
    /// The damage of all its hits.
    pub damage: u64,
    /// Frames its fights took.
    pub frames: u64,
    /// Its deaths (the level-sweep's deaths by class; session 44).
    pub deaths: u64,
    /// Heals eaten (or self-heals cast) inside its fights (session 45, survivability).
    pub meals: u64,
    /// After its last fight: the heals in its bag, the biggest one's HP and its most HP.
    pub heals: i64,
    /// ... the biggest heal's HP.
    pub heal_hp: i32,
    /// ... its most HP.
    pub hp_max: i32,
}

/// A fight that ended stuck or timed out ([`BrainStats::failed_fights`]).
#[derive(Clone, Debug, PartialEq)]
pub struct FailedFight {
    /// The bot's index.
    pub bot: u32,
    /// Its level and job.
    pub level: u32,
    /// Its job.
    pub job: u32,
    /// The monster's object id and the bot's.
    pub monster: u32,
    /// The bot's object id.
    pub me_obj: u32,
    /// The monster's `MoverProp` id and level.
    pub prop: u32,
    /// The monster's level.
    pub monster_level: u32,
    /// It flies.
    pub flying: bool,
    /// Stuck (out of reach, no progress) rather than timed out.
    pub stuck: bool,
    /// Swings and casts sent in the fight.
    pub sent: u64,
    /// ... of those, skill casts.
    pub casts: u64,
    /// The attack skill of the fight, if any.
    pub skill: Option<u32>,
    /// The text ids the server sent during the fight (refusals and the like).
    pub texts: Vec<i32>,
    /// Hits by others on that monster during the fight.
    pub others_hits: u64,
    /// The bot's own hits on any monster during the fight.
    pub any_hits: u64,
    /// The weapon in its right hand (item id).
    pub weapon: Option<u32>,
    /// Hits the server resolved on that monster in the fight (misses included).
    pub hits: u64,
    /// The horizontal distance to the monster at the end.
    pub dist: f32,
    /// The monster's height above the bot at the end (metres).
    pub dy: f32,
    /// Where the bot stood at the end.
    pub at: Vec3,
    /// The fight's frames.
    pub frames: u64,
}

/// Where a bot is and what it hunts, for the roster.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Its level.
    pub level: u32,
    /// The continent it is on (none outside Madrigal or the polygons).
    pub region: Option<String>,
    /// Its hunting ground: the monster and its level.
    pub ground: Option<String>,
    /// That ground's index in the hunting table (`None`: none, or following a party): the gating host keeps it as the bot's
    /// place ([`super::gate`]), not the town it may stand in on an errand.
    pub ground_index: Option<usize>,
    /// It follows a party's leader (party mode): its place is where it stands.
    pub following: bool,
    /// The leader of the party it is in (a real player; `None`: no party).
    pub leader: Option<u32>,
    /// That leader's level as last seen (the invitation, then its `SetLevel`s while in view).
    pub leader_level: Option<u32>,
}

/// Leaves the bot's ground in [`GroundUse`] when the brain ends, however it ends.
struct OnGround<'a> {
    crowd: &'a GroundUse,
    at: Option<usize>,
}

impl OnGround<'_> {
    fn go(&mut self, to: Option<usize>) {
        self.crowd.moved(self.at, to);
        self.at = to;
    }
}

impl Drop for OnGround<'_> {
    fn drop(&mut self) {
        self.crowd.moved(self.at, None);
    }
}

/// The end of a leg of `len` metres towards `to` that keeps clear of this bot's stuck walks (`stuck`: where it stopped, where it went,
/// against something the probes miss): the bearing itself first, then turning away from it by 15 degrees at a time up to 90 either
/// side. A line passing within [`STUCK_NEAR_M`] of such a spot is not taken, nor, standing at one, a line within 35 degrees of the walk
/// that stopped there. The pathfinder routes the leg as any other walk. `None` when every bearing is ruled out.
fn leg_around_stucks(from: Vec3, to: Vec3, len: f32, stuck: &[(Vec3, Vec3)]) -> Option<Vec3> {
    let avoids = |end: Vec3| {
        stuck.iter().all(|(at, goal)| {
            if dist(from, *at) <= STUCK_NEAR_M + 1.0 {
                let gone = (goal.z - at.z).atan2(goal.x - at.x);
                let here = (end.z - from.z).atan2(end.x - from.x);
                let mut diff = (gone - here).abs() % std::f32::consts::TAU;
                if diff > std::f32::consts::PI {
                    diff = std::f32::consts::TAU - diff;
                }
                diff > 35f32.to_radians()
            } else {
                seg_dist(from, end, *at) > STUCK_NEAR_M
            }
        })
    };
    let bearing = (to.z - from.z).atan2(to.x - from.x);
    [0i32, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6]
        .into_iter()
        .map(|k| {
            let a = bearing + (k as f32 * 15.0).to_radians();
            Vec3::new(from.x + a.cos() * len, from.y, from.z + a.sin() * len)
        })
        .find(|end| avoids(*end))
}

/// A leg passing closer than this to a spot where the bot got stuck is not taken.
const STUCK_NEAR_M: f32 = 3.0;
/// The stuck spots a bot remembers.
const STUCK_MEMORY: usize = 8;

/// The horizontal distance from `p` to the segment `a`-`b`.
fn seg_dist(a: Vec3, b: Vec3, p: Vec3) -> f32 {
    let (dx, dz) = (b.x - a.x, b.z - a.z);
    let len2 = dx * dx + dz * dz;
    let t = if len2 < 1e-6 {
        0.0
    } else {
        (((p.x - a.x) * dx + (p.z - a.z) * dz) / len2).clamp(0.0, 1.0)
    };
    let (qx, qz) = (a.x + dx * t, a.z + dz * t);
    ((p.x - qx).powi(2) + (p.z - qz).powi(2)).sqrt()
}

/// A point `m` metres from `from`, directly away from `danger`.
fn away(from: Vec3, danger: Vec3, m: f32) -> Vec3 {
    let (dx, dz) = (from.x - danger.x, from.z - danger.z);
    let len = (dx * dx + dz * dz).sqrt();
    let (ux, uz) = if len < 0.1 {
        (1.0, 0.0)
    } else {
        (dx / len, dz / len)
    };
    Vec3::new(from.x + ux * m, from.y, from.z + uz * m)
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
    /// Kit grants with pieces ([`super::kit`]; a top-up of penya alone is not counted) and the pieces they gave.
    pub kits: AtomicU64,
    /// ...
    pub kit_pieces: AtomicU64,
    /// Pills granted with the kit ([`super::kit::kit_heal`]).
    pub kit_heals: AtomicU64,
    /// Fashion pieces granted ([`super::fashion`]).
    pub fashion_pieces: AtomicU64,
    /// Fashion pieces put on.
    pub fashion_worn: AtomicU64,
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
    /// Runs from a boss or a monster far above the bot.
    pub fled: AtomicU64,
    /// Foods and potions used.
    pub healed: AtomicU64,
    /// Items put on.
    pub equipped: AtomicU64,
    /// First job changes done.
    pub job_changes: AtomicU64,
    /// Skills cast that the server took (attacks, Heal).
    pub skill_casts: AtomicU64,
    /// Per pick-up: frames from the kill to the start of the pick-up, frames the pick-up took, and whether everything was taken
    /// (the last [`STUCK_LOG`]; the user saw bots wait seconds before they took a drop, 2026-12-05).
    pub loot_log: Mutex<Vec<(u64, u64, bool)>>,
    /// Click walks that stalled and were tried again straight with the keys, jumping where pressed against something.
    pub jump_walks: AtomicU64,
    /// ... of those, the ones that got there.
    pub jump_walks_through: AtomicU64,
    /// Deaths that ended in an accepted Resurrection.
    pub resurrected: AtomicU64,
    /// Party members set back beside the leader after a revival at the lodestar.
    pub back_to_party: AtomicU64,
    /// Per bot (by index): what its fights sent and what landed (the measurement of the user's "some bots' attacks do not
    /// register", 2026-12-07, and of the damage by class at high levels).
    pub tally: Mutex<std::collections::BTreeMap<u32, Tally>>,
    /// The last fights that ended stuck or timed out ([`FailedFight`], at most [`STUCK_LOG`]).
    pub failed_fights: Mutex<Vec<FailedFight>>,
    /// Party invitations accepted.
    pub party_joins: AtomicU64,
    /// Party invitations declined by the level bands' rules ([`super::band::answer`]).
    pub party_declines: AtomicU64,
    /// Commands heard by chat ([`super::talk`]).
    pub commands: AtomicU64,
    /// Trades from the menu accepted, declined, and those that gave the bot something ([`super::obey::answer_trade`]).
    pub trades: AtomicU64,
    /// ...
    pub trade_declines: AtomicU64,
    /// ...
    pub trade_gifts: AtomicU64,
    /// Duels fought, declined and won ([`super::obey::answer_duel`]).
    pub duels: AtomicU64,
    /// ...
    pub duel_declines: AtomicU64,
    /// ...
    pub duel_wins: AtomicU64,
    /// Parties a player asked for by chat and got the lead of ([`super::party::Order::HandLead`]).
    pub lead_handed: AtomicU64,
    /// Bots raised to the player's level as they joined its party (rule 1 of the bands).
    pub party_jumps: AtomicU64,
    /// Fights joined with the party's leader.
    pub party_assists: AtomicU64,
    /// Heals cast on party members.
    pub party_heals: AtomicU64,
    /// Circle Healings cast for the party.
    pub party_circles: AtomicU64,
    /// Buffs cast on party members (and on itself by a party buffer) that the server took.
    pub party_buffs: AtomicU64,
    /// Buff sales of the town's buff sellers ([`super::seller`]): paid trades, buffs cast after.
    pub buff_sales: AtomicU64,
    /// Town bots that logged in flying and landed first ([`super::session_once`]).
    pub town_landings: AtomicU64,
    /// Resurrections cast on dead members that the server took.
    pub party_revives: AtomicU64,
    /// Hits a Full Assist took in a party without fighting back (it heals and keeps to its spot).
    pub party_held_back: AtomicU64,
    /// Shop visits (trips that opened a shop).
    pub shop_trips: AtomicU64,
    /// Trips that ended early (no shop, no teleport).
    pub shop_failed: AtomicU64,
    /// Stacks sold at shops.
    pub shop_sold: AtomicU64,
    /// Pieces bought at shops.
    pub shop_bought: AtomicU64,
    /// The last trips (at most [`STUCK_LOG`]): the frame, why, and what it did.
    pub shop_log: Mutex<Vec<(u64, super::shop::Why, super::shop::Trip)>>,
    /// Shop trips that flew to town with a Town Blinkwing.
    pub town_wings: AtomicU64,
    /// Flights to another continent with its Blinkwing ([`super::travel`]).
    pub continent_moves: AtomicU64,
    /// Attack skills left alone for a while after a fight in which each cast was refused.
    pub skills_parked: AtomicU64,
    /// Buffs a bot cast on itself.
    pub buffs_cast: AtomicU64,
    /// Refreshers and vital drinks drunk before a fight.
    pub drinks: AtomicU64,
    /// Flights that did not happen (no penya for the wing, no shop, the wing refused).
    pub travel_failed: AtomicU64,
    /// The last flights (at most [`STUCK_LOG`]): the frame, the bot's level, where to, and why not when it failed.
    pub travel_log: Mutex<Vec<Flight>>,
    /// Trips to a far hunting ground flown on a ride ([`super::travel::fly_over`]).
    pub ground_flights: AtomicU64,
    /// Flights to a ground that did not get there (the bot landed where it was; the teleport may follow).
    pub ground_flights_failed: AtomicU64,
    /// Trips to a far hunting ground by the admin teleport (no ride, below the flight level after stuck walks, a failed flight).
    pub ground_teleports: AtomicU64,
    /// Flights to a ground that landed off its drop point or high over the land (a ledge, a roof); the teleport took over.
    pub ground_roofs: AtomicU64,
    /// Catch-ups after being gated out (`gate`, the EXP of the time out of sight).
    pub catch_ups: AtomicU64,
    /// Bots put on their home ground at login (`gate::home_for`).
    pub homes_placed: AtomicU64,
    /// Hunting grounds picked from the table.
    pub grounds_picked: AtomicU64,
    /// Bots that left a ground over its capacity ([`HuntingTable::make_room`]).
    pub made_room: AtomicU64,
    /// Bots raised to their start level (`bots.min_level`, `bots.level_spread`).
    pub raised: AtomicU64,
    /// Raises that failed (the warning in the log says why).
    pub raise_failed: AtomicU64,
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

pub(super) fn bump(c: &AtomicU64) {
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

fn me_obj(b: &Bot) -> u32 {
    b.obj_id()
}

fn world_id(b: &Bot) -> u32 {
    b.world().world.as_ref().map_or(0, |w| w.id)
}

/// The stat that gets the next point: the one furthest below its share of the build (`100` STR .. `103` INT).
pub(super) fn next_stat(p: &Personality, spent: &[u32; 4]) -> i32 {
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

/// Why [`grind`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrindEnd {
    /// `stop` was set.
    Stopped,
    /// A vagrant reached the first job level ([`Wits::job_changes`]): the host changes the job and calls [`grind`] again.
    JobChange,
    /// It joined a player's party below the player's level (rule 1 of [`super::band`]): the host raises it to this level and calls
    /// [`grind`] again.
    Jump(u32),
}

/// How the bot answered an invitation.
enum Joined {
    /// It declined, or the accept went nowhere.
    No,
    /// It is in the party; `jump`: the level it is to be raised to; `lead_level`: the player's level.
    Yes {
        jump: Option<u32>,
        lead_level: Option<u32>,
    },
}

/// The leader of the bot's party and its level as known (`None` outside a party, or when the bot leads it).
fn party_lead(b: &Bot, known: &Status) -> (Option<u32>, Option<u32>) {
    let me = b.character_id();
    let lead = b
        .party()
        .party
        .as_ref()
        .filter(|p| p.members.len() > 1)
        .and_then(|p| p.leader())
        .filter(|l| *l != me);
    let level = lead.and_then(|l| {
        b.player_level(l).or_else(|| {
            (known.leader == Some(l))
                .then_some(known.leader_level)
                .flatten()
        })
    });
    (lead, level)
}

/// The level bands' verdict on a party with `leader` of level `lead_level` ([`super::band::answer`]; without [`Wits::party_rules`] or
/// the level it joins): `Ok((jump, helper))`, or why it declines. `claim`: a helper takes the party's one helper place now.
pub(super) fn band_decide(
    b: &Bot,
    leader: u32,
    lead_level: Option<u32>,
    w: &Wits<'_>,
    claim: bool,
) -> Result<(Option<u32>, bool), super::band::Why> {
    use super::band::{Answer, Why, answer};
    let (Some(rules), Some(player)) = (w.party_rules, lead_level) else {
        return Ok((None, false));
    };
    let bots_in = rules.parties.bots_with(leader, rules.index);
    match answer(b.fight().vitals.level, player, true, bots_in) {
        Answer::Join { helper: true, .. } if claim && !rules.parties.claim(leader, rules.index) => {
            Err(Why::HelperTaken)
        }
        Answer::Join { jump_to, helper } => Ok((jump_to, helper)),
        Answer::Decline(why) => Err(why),
    }
}

/// Answers `leader`'s invitation by the level bands' rules ([`super::band::answer`]; without [`Wits::party_rules`] it accepts): a
/// decline says why in an era-style line and refuses the invitation.
async fn answer_invite(b: &mut Bot, leader: u32, w: &Wits<'_>) -> Result<Joined, BotError> {
    use super::band::decline_line;
    let stats = w.stats;
    let lead_level = b
        .party()
        .invites
        .iter()
        .rev()
        .find(|i| i.leader_id == leader)
        .map(|i| i.leader_level)
        .filter(|l| *l > 0)
        .or_else(|| b.player_level(leader));
    let mut helper_of = None;
    let jump = match band_decide(b, leader, lead_level, w, true) {
        Ok((jump, helper)) => {
            if helper {
                helper_of = w.party_rules;
            }
            jump
        }
        Err(why) => {
            let seed = w.party_rules.map_or(0, |r| r.index);
            tracing::info!(target: "playerbots", "{} (level {}) declines a party of level {lead_level:?}: {why:?}", b.me().name, b.fight().vitals.level);
            let _ = b.say_line(decline_line(why, seed)).await;
            match b.party_decline(leader, 0).await {
                Ok(()) => {}
                Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                Err(e) => return Err(e),
            }
            bump(&stats.party_declines);
            return Ok(Joined::No);
        }
    };
    match b.party_accept(leader).await {
        Ok(_) => {
            if let Some(rules) = w.party_rules {
                rules.parties.join(leader, rules.index);
            }
            bump(&stats.party_joins);
            Ok(Joined::Yes { jump, lead_level })
        }
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
            if let Some(r) = helper_of {
                r.parties.release(r.index);
            }
            Ok(Joined::No)
        }
        Err(e) => Err(e),
    }
}

/// Plays until `stop` is set or the connection fails. Only an error that ends the session is returned.
#[allow(clippy::too_many_arguments)]
pub async fn grind(
    b: &mut Bot,
    me: u32,
    p: Personality,
    w: &Wits<'_>,
    stop: &AtomicBool,
    on_status: &(dyn Fn(&Status) + Sync),
) -> Result<GrindEnd, BotError> {
    let (map, claims, stats, table) = (w.map, w.claims, w.stats, w.table);
    let mut dice = Dice(super::names::mix(0x6121D ^ u64::from(me)));
    let mut spent = [0u32; 4];
    let mut level = b.fight().vitals.level;
    let mut status = Status {
        level,
        ..Status::default()
    };
    // a bot called again in a party (after its jump to the player's level) is still in it: the host must not take it as gone
    (status.leader, status.leader_level) = party_lead(b, &status);
    status.following = status.leader.is_some();
    on_status(&status);
    // the ground of the table the bot hunts on, and the level it was picked for
    let mut ground_at = OnGround {
        crowd: w.crowd,
        at: None,
    };
    let mut picked_for = 0u32;
    // gear the server did not put on, and the frame it was tried: tried again after [`GEAR_RETRY_FRAMES`] (an equip sent during a
    // cast's motion is ignored without a word; before, one such miss kept an item off for the whole session: the user's
    // Billposters of 85 carried their +6 shield in the bag, 2026-12-08)
    let mut refused: Vec<(u32, u64)> = Vec::new();
    // skills the server refused lately (a prerequisite's level, no MP or FP)
    let mut skill_refused = super::skills::Refusals::default();
    // the frame of the last kill, until its drop is looted (the loot log)
    let mut last_kill: Option<u64> = None;
    let mut gear_due = 0u64;
    // the last shop visit, and when the next is looked at
    let mut last_trip: Option<u64> = None;
    let mut shop_look = 0u64;
    // the next look at a flight to another continent
    let mut travel_look = 0u64;
    let mut crowd_look = 0u64;
    // party mode ([`super::party`])
    let mut party = super::party::PartyMind::default();
    // its canned party lines ([`super::lines`])
    let mut chatter = super::lines::Chatter::default();
    let mut answered_hits = b.fight().seq();
    let mut unreachable: Vec<u32> = Vec::new();
    // monsters the pathfinder found no way to, and until which frame they are left alone (a kill does not clear these)
    let mut no_way: Vec<(u32, u64)> = Vec::new();
    // drops the bot went for and did not get (another's loot rights, out of reach): never again
    let mut skip_items: Vec<u32> = Vec::new();
    // hunting grounds the bot ran against a wall for three times, and until which frame they are left alone
    let mut blocked: Vec<(Vec3, u64)> = Vec::new();
    let mut stuck_on: Option<(Vec3, u32)> = None;
    // where this bot's walks ended against something (the legs avoid those lines)
    let mut stuck_spots: Vec<(Vec3, Vec3)> = Vec::new();
    // the next look at a flight or teleport to a far ground (after one that failed)
    let mut far_look = 0u64;
    // a walk or a fight breaks off for an invitation (answered at the top of the next round)
    b.set_break_on_invite(true);
    if let Some(g) = w.gate {
        b.set_inbox(
            std::sync::Arc::clone(&g.inbox),
            std::sync::Arc::clone(&g.poke),
        );
    }
    // friends ([`super::friends`]): the friend list as last synced, the requests and joins answered, the greeting at login, the
    // party time and kills not yet noted, the leave at the end of the play time
    let mut friend_list: super::friends::ListMark = (0, 0, 0, 0);
    let (mut requests_seen, mut joins_seen) = (0u64, 0u64);
    let mut login_greeting = true;
    let mut party_mark: Option<(u32, u64)> = None;
    let mut party_kills = 0u32;
    let mut leaving: Option<u64> = None;
    // a bot that logged out in the air (or whose flight broke off) comes down first
    if b.flying() {
        let _ = b.land().await;
    }
    // the skills of its level (the prerequisites raised): at the start and at each level-up; and skills cost it no MP or FP
    if let Some(sa) = w.shops {
        bot_edit(b, sa, "unlock_skills").await?;
        bot_edit(b, sa, "free_casting").await?;
        practise(b, sa, p.archetype).await?;
    }
    // the kit of its level ([`super::kit`]): looked at once at the start and at each level-up
    let mut kit_due = true;
    // the fashion it wears ([`super::fashion`]; empty: none), drawn with the kit
    let mut look: Vec<u32> = Vec::new();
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
            status.level = level;
            kit_due = true;
            let (roll, pick) = (dice.unit(), dice.next());
            super::lines::say(
                b,
                &mut chatter,
                super::lines::Event::LevelUp,
                roll,
                pick,
                w.party_chatter,
            )
            .await?;
            if let Some(sa) = w.shops
                && !v.dead
            {
                bot_edit(b, sa, "unlock_skills").await?;
                practise(b, sa, p.archetype).await?;
            }
            if let Some(here) = b.pos() {
                status.region = table
                    .continent_of(world_id(b), here)
                    .map(|r| r.name.clone());
            }
            on_status(&status);
        }
        // the first job at 15, the second at 60
        let job = u32::try_from(b.skills().job).unwrap_or(0);
        if w.job_changes
            && !v.dead
            && ((job == 0 && level >= super::jobs::FIRST_JOB_LEVEL)
                || (super::jobs::is_expert(job) && level >= super::jobs::SECOND_JOB_LEVEL))
        {
            return Ok(GrindEnd::JobChange);
        }
        if kit_due && !v.dead {
            kit_due = false;
            if let Some(sa) = w.shops
                && w.kit_level > 0
                && level >= w.kit_level
            {
                grant_kit(b, sa, &p, job, level, w.kit_level, stats).await?;
            } else if let Some(sa) = w.shops
                && job != 0
            {
                // below the kit: parts far behind its level come from the shops' stock at once
                grant_catch_up(b, sa, &p, job, level, stats).await?;
                gear_due = 0;
            }
            // the fashion look of its level ([`super::fashion`]): the pieces it has not got are granted
            if let Some(sa) = w.shops
                && w.fashion
            {
                look = super::fashion::look(
                    u64::from(b.me().id_player),
                    b.config().character.sex,
                    level,
                    p.kind,
                    super::fashion::month_now(),
                    &|id| b.shared.item(id).is_some(),
                );
                grant_look(b, sa, &look, stats).await?;
            }
        }
        let bosses: Vec<Vec3> = seen
            .iter()
            .filter(|m| is_boss_class(m.class))
            .map(|m| m.pos)
            .collect();

        // the party's leader and its level (the host's ceiling follows the player's level, [`super::band`])
        let lead = party_lead(b, &status);
        if lead != (status.leader, status.leader_level) {
            (status.leader, status.leader_level) = lead;
            on_status(&status);
        }

        // 0. a player's invitation is answered first (party mode, [`super::party`]; the level bands' rules, [`super::band`])
        let invited = if v.dead { None } else { party.invitation(b) };
        if !v.dead {
            b.note_invites_answered();
        }
        if let Some(leader) = invited {
            if let Joined::Yes { jump, lead_level } = answer_invite(b, leader, w).await? {
                ground_at.go(None);
                status.ground = None;
                status.ground_index = None;
                status.following = true;
                status.leader = Some(leader);
                status.leader_level = lead_level;
                on_status(&status);
                if let Some(to) = jump {
                    return Ok(GrindEnd::Jump(to));
                }
            }
            continue;
        }

        // 0b. what was said to it (commands in party chat, whispers, `/say`) and the menu's trade and duel requests
        // ([`super::obey`]; session 47)
        if !v.dead {
            let heeded = super::obey::heed(b);
            if !heeded.is_empty() {
                for h in &heeded.heard {
                    let seed = (dice.next() & 0xffff) as u32;
                    super::obey::obey(
                        b,
                        h,
                        w,
                        &mut party,
                        &p,
                        level,
                        &mut skill_refused,
                        stats,
                        seed,
                    )
                    .await?;
                }
                if let Some(r) = &heeded.trade {
                    let (roll, seed) = (dice.unit(), (dice.next() & 0xffff) as u32);
                    let gifts = stats.trade_gifts.load(Ordering::Relaxed);
                    super::obey::answer_trade(b, r, &p, stats, roll, seed).await?;
                    if let Some(g) = w.gate
                        && stats.trade_gifts.load(Ordering::Relaxed) > gifts
                    {
                        use super::friends::{Deed, Who, remember};
                        remember(b, g, Who::Obj(r.from), Deed::Gift);
                    }
                }
                if let Some(r) = heeded.duel {
                    let (roll, seed) = (dice.unit(), (dice.next() & 0xffff) as u32);
                    let (duels, wins) = (
                        stats.duels.load(Ordering::Relaxed),
                        stats.duel_wins.load(Ordering::Relaxed),
                    );
                    super::obey::answer_duel(
                        b,
                        r,
                        &p,
                        level,
                        me,
                        stats,
                        &mut skill_refused,
                        roll,
                        seed,
                    )
                    .await?;
                    if let Some(g) = w.gate
                        && stats.duels.load(Ordering::Relaxed) > duels
                    {
                        use super::friends::{Deed, Who, remember};
                        let won = stats.duel_wins.load(Ordering::Relaxed) > wins;
                        remember(b, g, Who::Id(r.2), Deed::Duel { won });
                    }
                }
                continue;
            }
        }

        // 0d. friends ([`super::friends`]): the list in sync, friend requests answered, friends who came online greeted
        if let Some(g) = w.gate
            && !v.dead
        {
            friend_list = super::friends::sync(b, g, friend_list);
            let mut roll = || (dice.unit(), dice.next());
            requests_seen =
                super::friends::answer_requests(b, g, p.kind, requests_seen, &mut roll).await?;
            let login = login_greeting && b.messenger().game_joins > 0;
            joins_seen =
                super::friends::greet(b, g, joins_seen, login, w.party_chatter, &mut roll).await?;
            if login {
                login_greeting = false;
            }
        }

        // 0c. a GM's `/bot summon` ([`super::desk`], session 49): to the GM by the shop trip's teleport, "here"; a party ends the
        // summon (the leader decides now)
        if let Some(g) = w.gate
            && let Some(s) = {
                // the poke has done its work (it ended the walk or the fight under way): cleared, with a summon or without
                g.poke.store(false, Ordering::Relaxed);
                g.summoned()
            }
        {
            if super::party::in_party(b) {
                g.end_summon();
            } else if s.placed.is_none() && !v.dead {
                let to = Vec3::new(s.pos[0] + 1.5, s.pos[1], s.pos[2] + 1.5);
                let there = match w.shops {
                    Some(sa) => super::shop::go(b, sa, s.world, to).await?,
                    None => false,
                };
                if there {
                    ground_at.go(None);
                    status.ground = None;
                    status.ground_index = None;
                    on_status(&status);
                    unreachable.clear();
                    if let Ok(mut m) = g.summon.lock()
                        && let Some(m) = m.as_mut()
                    {
                        m.placed = Some(std::time::Instant::now());
                    }
                    tracing::debug!(target: "playerbots", "{} summoned by {}: here", b.me().name, s.gm_name);
                    b.say_line(&format!("/w {} here", s.gm_name)).await?;
                } else {
                    // no admin access (a test without shops): it stays where it is
                    g.end_summon();
                }
                continue;
            }
        }

        // 1. dead: it waits [`REVIVE_WAIT_FRAMES`] for an Assist's Resurrection and takes it; else back to the lodestar, and a
        // party member is set back beside its leader (the user, 2026-12-05: "10 second delay so they accept revives", "instantly
        // teleported back to you instead of a walk back")
        if v.dead {
            bump(&stats.deaths);
            let (roll, pick) = (dice.unit(), dice.next());
            super::lines::say(
                b,
                &mut chatter,
                super::lines::Event::Dead,
                roll,
                pick,
                w.party_chatter,
            )
            .await?;
            if let Ok(mut t) = stats.tally.lock() {
                let e = t.entry(me).or_default();
                e.archetype = Some(p.archetype);
                e.level = level;
                e.deaths += 1;
            }
            let offers = b.resurrection_offers();
            let lead_at = party.last_seen().filter(|_| super::party::in_party(b));
            let world = world_id(b);
            match b
                .wait_until(Duration::from_secs(REVIVE_WAIT_FRAMES / 60), |b| {
                    b.resurrection_offers() > offers || !b.fight().vitals.dead
                })
                .await
            {
                Ok(()) => {}
                Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                Err(e) => return Err(e),
            }
            if b.fight().vitals.dead
                && b.resurrection_offers() > offers
                && b.accept_resurrection().await?
            {
                bump(&stats.resurrected);
                b.run_frames(60).await?;
                let (roll, pick) = (dice.unit(), dice.next());
                super::lines::say(
                    b,
                    &mut chatter,
                    super::lines::Event::Revived,
                    roll,
                    pick,
                    w.party_chatter,
                )
                .await?;
                continue;
            }
            if !b.fight().vitals.dead {
                continue;
            }
            b.revive(ReviveKind::Lodestar).await?;
            b.wait_until(Duration::from_secs(60), Bot::world_ready)
                .await?;
            unreachable.clear();
            if let (Some(at), Some(sa)) = (lead_at, w.shops)
                && super::shop::go(b, sa, world, Vec3::new(at.x + 1.5, at.y, at.z + 1.5)).await?
            {
                bump(&stats.back_to_party);
            }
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
        // a boss, or a monster far above the bot's level (its margin and [`TOO_STRONG`] more), hits it: the bot runs
        let danger_hit = attacker.and_then(|a| {
            seen.iter()
                .find(|m| {
                    m.id == a
                        && (is_boss_class(m.class)
                            || m.level >= level + p.level_margin + TOO_STRONG)
                })
                .map(|m| m.pos)
        });
        // ... as from a boss that comes close (their fights come later); in a party the leader decides what is fought: the bot
        // stays (the user, 2026-12-08: party bots left the leader's fight against a giant)
        if let Some(here) = b.pos().filter(|_| !super::party::in_party(b))
            && let Some(boss) = danger_hit.or_else(|| {
                bosses
                    .iter()
                    .copied()
                    .filter(|p| dist(here, *p) < FLEE_M)
                    .min_by(|a, c| dist(here, *a).total_cmp(&dist(here, *c)))
            })
        {
            bump(&stats.fled);
            match b
                .walk_to(away(here, boss, FLEE_RUN_M), WalkMode::Click, 3.0)
                .await
            {
                Ok(_) => {}
                Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                Err(e) => return Err(e),
            }
            continue;
        }
        // a Full Assist in a party never fights (the user, 2026-12-05 and session 46): the party takes the monster off it
        let pacifist = super::party::in_party(b)
            && super::party::Role::of(p.archetype) == super::party::Role::Support
            && b.skills()
                .slot_of(flyff_common::defs::skill::SI_ASS_HEAL_HEALING)
                .is_some();
        if pacifist && attacker.is_some() {
            bump(&stats.party_held_back);
        }
        // in a party the leader's fight comes first: party mode below takes it; the bot's own attacker waits (it stays in
        // `taken` and is answered at the next hit once the leader's monster is dead)
        let leads = super::party::leader_fight(b, &seen).is_some_and(|m| Some(m.id) != attacker);
        // a healer with a member to heal heals first (party mode), its attacker waits
        let heals_first = super::skills::heal_skill(b, &skill_refused).is_some()
            && super::party::heal_watch(b, p.archetype).is_some_and(|w| w.someone_low(b));
        if let Some(a) = attacker.filter(|_| !pacifist && !leads && !heals_first)
            && let Some(m) = seen.iter().find(|m| m.id == a)
        {
            if super::party::in_party(b) {
                tracing::debug!(target: "party_trace", "{} f{}: fight back", b.me().name, b.frame());
            }
            if fight(b, m, &p, stats, me, level, &mut skill_refused).await? {
                last_kill = Some(b.frame());
            }
            continue;
        }

        // 3. loot what lies close, at once after the fight: before resting, eating, stat points and gear (a bot sat down to
        // rest beside its drop for 23 s, the user saw them wait, 2026-12-05)
        let items: Vec<_> = b
            .ground_items_within(6.0)
            .into_iter()
            .filter(|(id, _)| !skip_items.contains(id))
            .take(3)
            .collect();
        if !items.is_empty() {
            let waited = last_kill.take().map_or(0, |k| b.frame().saturating_sub(k));
            let t0 = b.frame();
            if super::party::in_party(b) {
                tracing::debug!(target: "party_trace", "{} f{}: loot", b.me().name, b.frame());
            }
            let r = b.pick_up(&items).await?;
            if let Ok(mut log) = stats.loot_log.lock() {
                if log.len() >= STUCK_LOG {
                    log.remove(0);
                }
                log.push((waited, b.frame() - t0, r.picks.iter().all(|p| p.picked)));
            }
            skip_items.extend(r.picks.iter().filter(|p| !p.picked).map(|p| p.obj));
            if skip_items.len() > 64 {
                skip_items.drain(..32);
            }
            continue;
        }

        // 4. gear: what it picked up and may wear, now and then
        if b.frame() >= gear_due {
            gear_due = b.frame() + GEAR_EVERY_FRAMES;
            let job = u32::try_from(b.skills().job).unwrap_or(0);
            let now = b.frame();
            refused.retain(|(_, at)| now.saturating_sub(*at) < GEAR_RETRY_FRAMES);
            let skip: Vec<u32> = refused.iter().map(|(id, _)| *id).collect();
            for obj in
                super::gear::upgrades(b, level, b.config().character.sex, job, p.archetype, &skip)
            {
                let Some(item_id) = b.items.get(obj).map(|i| i.item_id()) else {
                    continue;
                };
                // a Blade's weaker right-hand weapon comes off first ([`super::gear::blade_right_first`])
                if b.shared.item(item_id).and_then(|r| r.parts) == Some(super::gear::PARTS_RWEAPON)
                    && super::gear::blade_right_first(b, job, p.archetype)
                {
                    b.unequip(super::gear::PARTS_RWEAPON).await?;
                }
                b.equip(obj).await?;
                if b.items.part_of(obj).is_some() {
                    bump(&stats.equipped);
                } else {
                    refused.push((item_id, b.frame()));
                }
            }
            // its look: each piece in the bag goes on where something else (or nothing) is worn
            for item_id in &look {
                if skip.contains(item_id) {
                    continue;
                }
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
                let Some(obj) = b
                    .items
                    .bag()
                    .into_iter()
                    .find(|(_, it)| it.item_id() == *item_id)
                    .map(|(_, it)| it.obj_id())
                else {
                    continue;
                };
                b.equip(obj).await?;
                if b.items.part_of(obj).is_some() {
                    bump(&stats.fashion_worn);
                } else {
                    refused.push((*item_id, b.frame()));
                }
            }
        }

        // 4b. the shop: sell, buy food and gear (a simulated trip, [`super::shop`]); in a party only for what it needs to keep up
        if let Some(sa) = w.shops
            && b.frame() >= shop_look
        {
            let in_party = super::party::in_party(b);
            shop_look = b.frame() + SHOP_LOOK_FRAMES;
            // the kit's pills, again now and then (the most HP seen grows after a raise: the right pill comes later)
            if w.kit_level > 0 && level >= w.kit_level && !v.dead && !kit_pills(b).is_empty() {
                let job = u32::try_from(b.skills().job).unwrap_or(0);
                grant_kit(b, sa, &p, job, level, w.kit_level, stats).await?;
            }
            let me = super::shop::Me {
                level,
                sex: b.config().character.sex,
                job: u32::try_from(b.skills().job).unwrap_or(0),
                archetype: p.archetype,
                hp_max: v.hp_max_seen.max(1),
            };
            if let Some(why) = super::shop::due(b, me, &sa.table, last_trip, in_party) {
                last_trip = Some(b.frame());
                let town_wing = table.town_wing().map(|t| t.item);
                if super::party::in_party(b) {
                    tracing::debug!(target: "party_trace", "{} f{}: shop {why:?}", b.me().name, b.frame());
                }
                let (roll, pick) = (dice.unit(), dice.next());
                super::lines::say(
                    b,
                    &mut chatter,
                    super::lines::Event::Shop,
                    roll,
                    pick,
                    w.party_chatter,
                )
                .await?;
                let trip = super::shop::visit(b, sa, me, town_wing).await?;
                if trip.shops > 0 {
                    bump(&stats.shop_trips);
                }
                if trip.winged {
                    bump(&stats.town_wings);
                }
                if trip.failed.is_some() {
                    bump(&stats.shop_failed);
                }
                stats
                    .shop_sold
                    .fetch_add(u64::from(trip.sold), Ordering::Relaxed);
                stats
                    .shop_bought
                    .fetch_add(u64::from(trip.bought), Ordering::Relaxed);
                tracing::debug!(target: "playerbots", "{}: shop ({why:?}): {trip:?}", b.me().name);
                if let Ok(mut log) = stats.shop_log.lock() {
                    if log.len() >= STUCK_LOG {
                        log.remove(0);
                    }
                    log.push((b.frame(), why, trip));
                }
                // what it bought goes on at once
                gear_due = 0;
                continue;
            }
        }

        // 5. stat points: in bursts, as a player clicks them away (session 46: one a round, a bot fresh from a raise or a jump
        // spent 124 points in 25 s lockstep, minutes on the user's busy host, before it followed its party)
        if v.gp > 0 {
            if super::party::in_party(b) {
                tracing::debug!(target: "party_trace", "{} f{}: {} stat points", b.me().name, b.frame(), v.gp);
            }
            for _ in 0..v.gp.min(STAT_BURST) {
                // a vagrant puts all into strength (the job change gives the points back for the build, the user, 2026-12-04); a
                // noob spreads them by its loose build from the start
                let stat = if b.skills().job == 0 && p.kind != Kind::Noob {
                    100
                } else {
                    next_stat(&p, &spent)
                };
                b.send(pb::IncStatLevel { stat_id: stat });
                if let Some(s) = spent.get_mut((stat - 100) as usize) {
                    *s += 1;
                }
                bump(&stats.stat_points);
            }
            b.run_frames(STAT_BURST_FRAMES).await?;
            continue;
        }

        // 6. hurt: eat while the bag has plenty, else sit and rest
        let hp_max = v.hp_max_seen.max(1);
        if let Some(h) = v.hp
            && (h as f32) < p.rest_below * hp_max as f32
        {
            // an Assist heals itself
            if let Some(heal) = super::skills::heal_skill(b, &skill_refused) {
                if b.use_skill_on_self(heal).await?.accepted() {
                    bump(&stats.skill_casts);
                    b.run_frames(30).await?;
                    continue;
                }
                skill_refused.note(heal, b.frame());
            }
            if super::gear::heal_count(b) > KEEP_HEALS
                && let Some(obj) = super::gear::heal_for(b, hp_max - h)
            {
                b.use_item(obj).await?;
                bump(&stats.healed);
                b.run_frames(30).await?;
                continue;
            }
            let full = (hp_max as f32 * 0.9) as i32;
            // its leader fights: no rest, party mode below takes it into the fight (session 47, the user: follow the leader).
            // Before, the rest's wait ended at once on it and the bot came back here without a frame passing: in a party of 8
            // one hurt Blade spun 16 million times and froze its whole lockstep group (session 48)
            let leader_fights = super::party::in_party(b)
                && super::party::leader_fight(b, &monsters_in_view(b)).is_some();
            // a party's healer does not sit down beside its party: Heal comes again when the skill allows
            if !leader_fights
                && super::party::in_party(b)
                && super::party::Role::of(p.archetype) == super::party::Role::Support
                && super::skills::heal_skill(b, &skill_refused).is_some()
            {
                b.run_frames(20).await?;
                continue;
            } else if !leader_fights {
                // an invitation ends the rest, and so does a leader who walks off (session 46: bots joined and followed minutes
                // later), and a command, trade or duel request (session 47)
                if super::party::in_party(b) {
                    tracing::debug!(target: "party_trace", "{} f{}: rest", b.me().name, b.frame());
                }
                let since = b.frame();
                match b
                    .wait_until(Duration::from_secs(90), |b| {
                        let f = &b.fight().vitals;
                        f.dead
                            || f.hp.is_some_and(|h| h >= full)
                            || party.invited(b)
                            || b.talk_waiting()
                            || super::party::leader_left(b, since)
                            // its leader fights: up and with it (session 47, the user: follow the leader)
                            || (super::party::in_party(b)
                                && super::party::leader_fight(b, &monsters_in_view(b)).is_some())
                    })
                    .await
                {
                    Ok(()) => {}
                    Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                    Err(e) => return Err(e),
                }
                // a rest that ended at once (its reason was there already): time still passes
                if b.frame() == since {
                    b.run_frames(10).await?;
                }
                continue;
            }
        }

        // P0. friends in a party ([`super::friends`]): the time and kills with the leader noted every 10 s (and the bot may ask to
        // be friends); at the end of its play time a friend's party bot says so, finishes the fight and logs off
        if let Some(g) = w.gate {
            let lead = status.leader.filter(|_| super::party::in_party(b));
            let frame = b.frame();
            match (party_mark, lead) {
                (Some((l, since)), Some(now_l)) if l == now_l && frame < since + 600 => {}
                (Some((l, since)), _) => {
                    let secs = frame.saturating_sub(since) / 60;
                    let killed = std::mem::take(&mut party_kills);
                    for k in 0..killed.max(1) {
                        let roll = dice.unit();
                        super::friends::party_time(
                            b,
                            g,
                            p.kind,
                            l,
                            if k == 0 { secs } else { 0 },
                            k < killed,
                            roll,
                        )
                        .await?;
                    }
                    party_mark = lead.map(|l| (l, frame));
                }
                (None, Some(l)) => party_mark = Some((l, frame)),
                (None, None) => {}
            }
            let now_s = super::friends::now_s();
            if let Some(l) = lead
                && g.play_times.load(Ordering::Relaxed)
                && super::friends::friend_leads(g, l)
                && super::friends::done_playing(
                    me,
                    p.kind,
                    g.online_since.load(Ordering::Relaxed),
                    now_s,
                )
            {
                match leaving {
                    None => {
                        b.say_line(&format!("/p {}", super::friends::LEAVING))
                            .await?;
                        leaving = Some(frame);
                    }
                    Some(at) => {
                        let last_fight = b.fight().taken.last().map(|h| h.frame).max(last_kill);
                        if super::friends::leave_now(at, frame, last_fight) {
                            b.say_line(&format!("/p {}", super::friends::GONE)).await?;
                            match b.party_leave().await {
                                Ok(()) => {}
                                Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                                Err(e) => return Err(e),
                            }
                            tracing::info!(target: "playerbots", "{} leaves the party: its play time is over", b.me().name);
                            g.off_until.store(
                                super::friends::next_session(me, p.kind, now_s),
                                Ordering::Relaxed,
                            );
                            g.want.store(false, Ordering::Relaxed);
                            g.stop.store(true, Ordering::Relaxed);
                            b.run_frames(30).await?;
                            continue;
                        }
                    }
                }
            } else {
                leaving = None;
            }
        }

        // P. party mode: with a player it heals, revives, buffs, fights the leader's fight and follows; no ground of its own
        let sup = support(b, &p, level, &skill_refused);
        // its party lines: low HP in a fight (not the healer: it heals itself), a healer out of MP
        if super::party::in_party(b) {
            let v = &b.fight().vitals;
            let fighting = b
                .fight()
                .taken
                .last()
                .is_some_and(|h| h.frame + 300 > b.frame());
            let low_hp = fighting
                && sup.role != super::party::Role::Support
                && v.hp
                    .is_some_and(|h| (h as f32) < 0.3 * v.hp_max_seen.max(1) as f32);
            let oom = sup.role == super::party::Role::Support
                && v.mp_max_seen > 0
                && v.mp
                    .is_some_and(|m| (m as f32) < 0.15 * v.mp_max_seen as f32);
            let event = if low_hp {
                Some(super::lines::Event::LowHp)
            } else if oom {
                Some(super::lines::Event::Oom)
            } else {
                None
            };
            if let Some(e) = event {
                let (roll, pick) = (dice.unit(), dice.next());
                super::lines::say(b, &mut chatter, e, roll, pick, w.party_chatter).await?;
            }
        }
        if super::party::in_party(b)
            && sup.role == super::party::Role::Support
            && drink_up(b).await?
        {
            bump(&stats.drinks);
            skill_refused.clear();
        }
        if let Some(order) = party.order(b, &seen, &sup) {
            tracing::debug!(target: "party_trace", "{} f{}: {order:?} (heal size {:?})", b.me().name, b.frame(), sup.heal_size);
            use super::party::Order;
            match order {
                Order::Accept(leader) => {
                    if let Joined::Yes { jump, lead_level } = answer_invite(b, leader, w).await? {
                        // its own monster is the leader's business now
                        ground_at.go(None);
                        status.ground = None;
                        status.ground_index = None;
                        status.following = true;
                        status.leader = Some(leader);
                        status.leader_level = lead_level;
                        on_status(&status);
                        if let Some(to) = jump {
                            return Ok(GrindEnd::Jump(to));
                        }
                    }
                }
                Order::HandLead(player) => {
                    // the player asked for the party by chat and joined: it leads, by the bands' rules as an invitation
                    party.lead_handed();
                    match band_decide(b, player, b.player_level(player), w, true) {
                        Err(why) => {
                            let seed = w.party_rules.map_or(0, |r| r.index);
                            let _ = b.party_say(super::band::decline_line(why, seed)).await;
                            bump(&stats.party_declines);
                            match b.party_leave().await {
                                Ok(()) => {}
                                Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                                Err(e) => return Err(e),
                            }
                        }
                        Ok((jump, _)) => {
                            b.send(pb::PartyChangeLeader { new_leader: player });
                            b.run_frames(30).await?;
                            if let Some(rules) = w.party_rules {
                                rules.parties.join(player, rules.index);
                            }
                            bump(&stats.lead_handed);
                            bump(&stats.party_joins);
                            ground_at.go(None);
                            status.ground = None;
                            status.ground_index = None;
                            status.following = true;
                            status.leader = Some(player);
                            status.leader_level = b.player_level(player);
                            on_status(&status);
                            if let Some(to) = jump {
                                return Ok(GrindEnd::Jump(to));
                            }
                        }
                    }
                }
                Order::Leave => match b.party_leave().await {
                    Ok(()) => {}
                    Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                    Err(e) => return Err(e),
                },
                Order::Heal { skill, target } => {
                    // a Billposter puts its stick on first ([`hold_for`])
                    hold_for(b, skill).await?;
                    let r = b.use_skill(skill, target).await?;
                    if r.accepted() {
                        bump(&stats.party_heals);
                        bump(&stats.skill_casts);
                        // the cast's motion: a cast sent during it is refused without a word (session 46: every other one); its
                        // end on the own sim, not a fixed wait (session 48: 90 frames, longer than the motion)
                        b.wait_cast_over(BUFF_GAP_FRAMES).await?;
                    } else {
                        if !r.texts.is_empty() {
                            heal_refused(b, &r.texts, skill, target, &mut skill_refused).await?;
                        }
                        // a silent refusal (still in a swing): tried again next round
                        b.run_frames(20).await?;
                    }
                }
                Order::Circle(skill) => {
                    hold_for(b, skill).await?;
                    let r = b.use_skill_on_self(skill).await?;
                    if r.accepted() {
                        bump(&stats.party_circles);
                        bump(&stats.skill_casts);
                    } else if !r.texts.is_empty() {
                        skill_refused.note(skill, b.frame());
                    }
                    b.run_frames(20).await?;
                }
                Order::Revive { skill, target } | Order::Buff { skill, target } => {
                    let revive = matches!(order, Order::Revive { .. });
                    hold_for(b, skill).await?;
                    let r = b.use_skill(skill, target).await?;
                    if r.accepted() {
                        bump(if revive {
                            &stats.party_revives
                        } else {
                            &stats.party_buffs
                        });
                        bump(&stats.skill_casts);
                        // the cast's motion: a cast sent during it is refused without a word
                        b.wait_cast_over(BUFF_GAP_FRAMES).await?;
                    } else {
                        if r.texts.is_empty() {
                            // still in a motion: again next round
                            party.forget_cast(skill, target);
                        } else {
                            // a told reason (the weapon, MP, out of reach): left alone for a while
                            skill_refused.note(skill, b.frame());
                        }
                        b.run_frames(20).await?;
                    }
                }
                Order::Assist(m) => {
                    bump(&stats.party_assists);
                    if fight(b, &m, &p, stats, me, level, &mut skill_refused).await? {
                        last_kill = Some(b.frame());
                        party_kills += 1;
                    }
                }
                Order::Follow(to) => {
                    // a Billposter's stick goes back to the bag once its casts are done
                    back_to_fight(b, p.archetype).await?;
                    let walked = b.walk_to(to, WalkMode::Click, 0.8).await;
                    match over_it(b, stats, to, walked).await? {
                        Ok(_) => {}
                        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                        Err(e) => return Err(e),
                    }
                }
                Order::Rejoin(at) => {
                    // set back beside the leader, as after a death (the shop trip's teleport); without the shops it walks
                    let world = world_id(b);
                    let back = match w.shops {
                        Some(sa) => {
                            super::shop::go(b, sa, world, Vec3::new(at.x + 1.5, at.y, at.z + 1.5))
                                .await?
                        }
                        None => false,
                    };
                    if back {
                        bump(&stats.back_to_party);
                    } else {
                        match b.walk_to(at, WalkMode::Click, 0.8).await {
                            Ok(_) => {}
                            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
                // between fights: one of its own missing buffs at a time (none at a fight's start in a party)
                Order::Wait => {
                    back_to_fight(b, p.archetype).await?;
                    if !self_buffs(b, &p, stats, level, &mut skill_refused, 1).await? {
                        b.run_frames(15).await?;
                    }
                }
            }
            continue;
        }

        // S. summoned by a GM and standing by it ([`super::desk`]): it waits there (keeps its buffs, fights back, obeys)
        // until the summon's time is up ([`super::gate::SUMMON_HOLD`])
        if let Some(g) = w.gate {
            match g.summon.lock().ok().and_then(|s| s.clone()) {
                Some(s) if s.holds() => {
                    if !self_buffs(b, &p, stats, level, &mut skill_refused, 1).await? {
                        b.run_frames(30).await?;
                    }
                    continue;
                }
                Some(_) => g.end_summon(),
                None => {}
            }
        }

        // the hunting ground of the bot's level, picked again at each level (before the fights: a bot with Aibatts all around
        // never got to step 7 and stayed on them at level 6, the user's world, 2026-12-04)
        let now = b.frame();
        blocked.retain(|(_, until)| *until > now);
        let avoid: Vec<Vec3> = blocked.iter().map(|(c, _)| *c).collect();
        let world = world_id(b);
        if !table.is_empty()
            && let Some(here) = b.pos()
        {
            let avoided: Vec<usize> = table
                .grounds
                .iter()
                .enumerate()
                .filter(|(_, g)| avoid.iter().any(|a| dist(*a, g.area.centre()) < 1.0))
                .map(|(i, _)| i)
                .collect();
            let mut stale = match ground_at.at.and_then(|i| table.grounds.get(i)) {
                None => true,
                Some(g) => {
                    g.world != world
                        || picked_for != level
                        || ground_at.at.is_some_and(|i| avoided.contains(&i))
                }
            };
            // a ground over its capacity (bots woke there, a player came): some of its bots make room
            if !stale
                && now >= crowd_look
                && let Some(at) = ground_at.at
            {
                crowd_look = now + CROWD_LOOK_FRAMES;
                if table.make_room(at, w.crowd, dice.unit()) {
                    bump(&stats.made_room);
                    stale = true;
                }
            }
            if stale {
                let want = Want {
                    world,
                    from: here,
                    level,
                    margin: p.level_margin,
                    below: p.level_below,
                    ideal: p.level_ideal,
                    bold: p.kind == Kind::Pro,
                    noise: dice.unit(),
                    at: ground_at.at,
                };
                // a ground it stands on that suits it is kept (it logged in on its home, or came back to it): a player who logs
                // in on a good ground hunts there (the user's test of 2026-12-07: bots woken beside the player flew off to
                // grounds of their own picking)
                let standing = table
                    .ground_at(world, here.x, here.z)
                    .filter(|i| !avoided.contains(i) && table.suits(&want, *i, w.crowd));
                // its continent has nothing of its level left and another one has: a wing there ([`super::travel`])
                if let Some(sa) = w.shops
                    && standing.is_none()
                    && now >= travel_look
                    && !super::party::in_party(b)
                    && let Some(far) = table.pick_far(&want, &avoided, w.crowd)
                    && let Some(g) = table.grounds.get(far)
                {
                    let to = table
                        .regions
                        .iter()
                        .find(|r| !r.town && r.id == g.region)
                        .map_or_else(|| format!("continent {}", g.region), |r| r.name.clone());
                    // no shop sells a wing there (v6: Darkon 3): the ground itself, reached as any far ground is (flown from the
                    // flight level, else the admin teleport; step 8). The level sweep (session 41): bots of 100+ revived in
                    // Flaris hunted Bangs for good.
                    if table.wing_to(g.region, level).is_none() {
                        ground_at.go(Some(far));
                        picked_for = level;
                        bump(&stats.grounds_picked);
                        bump(&stats.continent_moves);
                        status.ground = Some(format!("{} ({})", g.name, g.level));
                        status.ground_index = Some(far);
                        status.following = false;
                        status.region = Some(to.clone());
                        tracing::info!(target: "playerbots", "{} (level {level}) goes to {to} for {} ({}): no wing sold there", b.me().name, g.name, g.level);
                        on_status(&status);
                        continue;
                    }
                    let r = super::travel::fly_to(b, sa, table, g.region, level).await?;
                    match &r {
                        Ok(()) => {
                            bump(&stats.continent_moves);
                            tracing::info!(target: "playerbots", "{} (level {level}) flies to {to} for {} ({})", b.me().name, g.name, g.level);
                        }
                        Err(why) => {
                            bump(&stats.travel_failed);
                            travel_look = b.frame() + TRAVEL_RETRY_FRAMES;
                            tracing::info!(target: "playerbots", "{} (level {level}) stays: no flight to {to}: {why}", b.me().name);
                        }
                    }
                    if let Ok(mut log) = stats.travel_log.lock() {
                        if log.len() >= STUCK_LOG {
                            log.remove(0);
                        }
                        log.push((b.frame(), level, to, r.err()));
                    }
                    // picked again where it stands now
                    picked_for = 0;
                    continue;
                }
                let pick = standing.or_else(|| table.pick(&want, &avoided, w.crowd));
                ground_at.go(pick);
                picked_for = level;
                bump(&stats.grounds_picked);
                status.ground = pick
                    .and_then(|i| table.grounds.get(i))
                    .map(|g| format!("{} ({})", g.name, g.level));
                status.ground_index = pick;
                status.following = false;
                status.region = table.continent_of(world, here).map(|r| r.name.clone());
                tracing::debug!(target: "playerbots", "bot {me} (level {level}) hunts {:?} on {:?}", status.ground, status.region);
                on_status(&status);
            }
        }

        // 7. a monster that fits, close by
        no_way.retain(|(_, until)| *until > now);
        // on the way to its ground (the table's), the bot fights only what is close and still gives EXP: a level-10 player does
        // not stop for every Aibatt on the way (a noob of the test drifted off with 1197 Aibatt kills)
        let travelling = match (ground_at.at.and_then(|i| table.grounds.get(i)), b.pos()) {
            (Some(g), Some(here)) => !g.area.contains(here, IN_GROUND_M),
            _ => false,
        };
        // a ground below the bot's band (the outlevelled pick: nothing of its level on the continent, or anywhere: v6's monsters end
        // at 104) is fought down to its own level, else the bot refuses everything there (the level sweep, session 41: bots of
        // 100+ killed nothing for hours)
        let floor = ground_at
            .at
            .and_then(|i| table.grounds.get(i))
            .filter(|g| g.level + p.level_below < level)
            .map(|g| g.level.saturating_sub(1));
        let fits = |m: &&MonsterView| {
            huntable(m)
                && m.dist < if travelling { TRAVEL_ENGAGE_M } else { ENGAGE_M }
                && m.level <= level + p.level_margin
                // below that the game's EXP is 40 % or less (`solo_level_factor`)
                && (m.level + p.level_below >= level || floor.is_some_and(|f| m.level >= f))
                && !unreachable.contains(&m.id)
                && !no_way.iter().any(|(id, _)| *id == m.id)
                // one bot per monster, and not another player's fight
                && !claims.taken_by_other(m.id, me)
                && !fought_by_other(b, m.id)
                // not beside a boss: it would join the fight
                && !bosses.iter().any(|q| dist(*q, m.pos) < BOSS_KEEP_M)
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
            let out = fight(b, m, &p, stats, me, level, &mut skill_refused).await?;
            claims.release(m.id, me);
            if out {
                last_kill = Some(b.frame());
                unreachable.clear();
            } else {
                unreachable.push(m.id);
            }
            continue;
        }

        // 8. the hunting ground of the bot's level (the table), else a known one (the map), else explore
        let Some(here) = b.pos() else {
            b.run_frames(30).await?;
            continue;
        };
        let table_ground = ground_at.at.and_then(|i| table.grounds.get(i));
        let ground = match table_ground {
            // in its ground: it roams it (no ground to give up on: a wall here only ends this walk)
            Some(g) if g.area.contains(here, IN_GROUND_M) => None,
            Some(g) => Some(g.area.centre()),
            None => map
                .ground_for(world, here, level, p.level_margin, &avoid)
                .filter(|g| dist(here, *g) > CELL_M * 0.5 && dice.unit() > 0.15),
        };
        // a far ground of the table: flown to from the flight level, else (or when the flight fails) the admin teleport; below the
        // flight level the bot walks, and the teleport takes over after two stuck walks (the user, 2026-12-06: "fly, teleport
        // fallback"; the walks climbed the cliffs on the way to the Feferns)
        let walks_failed =
            ground.is_some_and(|g| stuck_on.is_some_and(|(s, n)| dist(s, g) < 1.0 && n >= 2));
        if let (Some(g), Some(tg)) = (ground, table_ground)
            && dist(here, g) > super::travel::FLY_FROM_M
            && (level >= super::travel::FLIGHT_LEVEL || walks_failed)
            && b.frame() >= far_look
            && !super::party::in_party(b)
        {
            let ride = if level >= super::travel::FLIGHT_LEVEL {
                super::travel::ride_in_bag(b, level)
            } else {
                None
            };
            let r = super::travel::reach_ground(b, ride, tg, g, w.shops, stop).await?;
            // broken off for a call (an invitation, a command, a GM's summon): answered at the top of the next round; the
            // flight is tried again after it
            if r.flight_failed.as_deref() == Some(super::travel::BROKEN_OFF) {
                continue;
            }
            if r.flown {
                bump(&stats.ground_flights);
            }
            if let Some(why) = &r.flight_failed {
                bump(&stats.ground_flights_failed);
                tracing::info!(target: "playerbots", "{} (level {level}): no flight to {}: {why}", b.me().name, tg.name);
            }
            if r.landed_off {
                bump(&stats.ground_roofs);
                tracing::info!(target: "playerbots", "{} (level {level}): landed off its spot at {}; down by teleport", b.me().name, tg.name);
            }
            if r.teleported {
                bump(&stats.ground_teleports);
                stuck_on = None;
            }
            let there = r.there;
            if there {
                continue;
            }
            // nothing took it there: it walks, and the next try is in a minute
            far_look = b.frame() + 60 * 60;
        }
        let goal = match (ground, table_ground) {
            (None, Some(g)) => {
                let q = g.area.at(0.1 + 0.8 * dice.unit(), 0.1 + 0.8 * dice.unit());
                Vec3::new(q.x, here.y, q.z)
            }
            (Some(g), tg) => {
                // at most 60 m per walk: monsters met on the way are fought
                let d = dist(here, g);
                let k = (60.0 / d).min(1.0);
                let straight = Vec3::new(
                    here.x + (g.x - here.x) * k,
                    here.y,
                    here.z + (g.z - here.z) * k,
                );
                // a far ground of the table, and the bot got stuck on its way: the next legs keep clear of those walks (else it
                // runs into the same house again and again; the pathfinder misses what stopped it)
                match tg {
                    Some(_) if d > 25.0 && !stuck_spots.is_empty() => {
                        leg_around_stucks(here, g, d.min(60.0), &stuck_spots).unwrap_or(straight)
                    }
                    _ => straight,
                }
            }
            (None, None) => {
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
                // a ground of the table is far and walked in legs: one leg without a path says little about the ground (only
                // three stuck walks give it up, below)
                if let Some(g) = ground
                    && table_ground.is_none()
                {
                    blocked.push((g, b.frame() + 5 * 60 * 60));
                }
                stats.no_path.fetch_add(1, Ordering::Relaxed);
                b.walk_to(goal, WalkMode::Click, 2.0).await
            }
        };
        let walked = over_it(b, stats, goal, walked).await?;
        match walked {
            Ok(_) => stuck_on = None,
            // broken off for an invitation: answered at the top of the next round
            Err(_) if b.invite_waiting() => {}
            Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
                bump(&stats.stuck_walks);
                if let Some(at) = b.pos() {
                    if stuck_spots.len() >= STUCK_MEMORY {
                        stuck_spots.remove(0);
                    }
                    stuck_spots.push((at, goal));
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
    Ok(GrindEnd::Stopped)
}

/// A click walk that stalled (`walked` a timeout) is tried again straight at `goal` with the keys, jumping where the bot is pressed
/// against something ([`WalkMode::Jump`]): the click's mover stops at the rail of Flaris where a key walk crosses it
/// (`tests/playerbot_jump.rs`: 3 of 8 blocked directions stopped a click, none a key walk; the user, 2026-12-05: "we should have
/// them able to jump"). Returns the jump walk's result, or the first timeout when that one stalled too.
async fn over_it(
    b: &mut Bot,
    stats: &BrainStats,
    goal: Vec3,
    walked: Result<crate::bot::Arrival, BotError>,
) -> Result<Result<crate::bot::Arrival, BotError>, BotError> {
    match walked {
        // broken off for an invitation: no stuck walk, no retry
        Err(e) if b.invite_waiting() => Ok(Err(e)),
        Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {
            bump(&stats.jump_walks);
            match b.walk_to(goal, WalkMode::Jump, 2.0).await {
                Ok(a) => {
                    bump(&stats.jump_walks_through);
                    Ok(Ok(a))
                }
                Err(e2) if matches!(e2.kind, BotErrorKind::Timeout(_)) => Ok(Err(e)),
                Err(e2) => Err(e2),
            }
        }
        w => Ok(w),
    }
}

/// One fight; `true` when the monster died.
/// One of the bot's own character edits ([`super::jobs::bot_edit`]: `unlock_skills`, `free_casting`), the bot playing on while the
/// call waits (under lockstep the game thread ticks only with it). A refusal (dead, or offline) is only logged: it is asked again
/// at the next level or start.
async fn bot_edit(b: &mut Bot, sa: &super::shop::ShopAccess, what: &str) -> Result<(), BotError> {
    let character = b.me().id_player;
    let call = super::jobs::bot_edit(sa.addr, &sa.token, character, what);
    tokio::pin!(call);
    for _ in 0..1500 {
        tokio::select! {
            r = &mut call => {
                if let Err(e) = r {
                    tracing::debug!(target: "playerbots", "{}: no {what}: {e:#}", b.me().name);
                }
                return Ok(());
            }
            r = b.run_frames(4) => r?,
        }
    }
    Ok(())
}

/// The skills the bot has practised by its level ([`super::skills::practised`]), raised where the bot's
/// own are lower (one admin edit; nothing to do: no call). The bot plays on while the call waits, as [`bot_edit`].
pub(super) async fn practise(
    b: &mut Bot,
    sa: &super::shop::ShopAccess,
    a: Archetype,
) -> Result<(), BotError> {
    let job = u32::try_from(b.skills().job).unwrap_or(0);
    let floors = super::skills::practised(b.fight().vitals.level, job, a);
    practise_to(b, sa, floors).await
}

/// Raises the bot's skills to `floors` `(skill, level)` where its own are lower (one admin edit; the server keeps each within
/// the skill's maximum).
pub(super) async fn practise_to(
    b: &mut Bot,
    sa: &super::shop::ShopAccess,
    floors: Vec<(u32, u32)>,
) -> Result<(), BotError> {
    let floors: Vec<(u32, u32)> = floors
        .into_iter()
        .filter(|&(id, to)| b.skills().slot_of(id).is_some() && b.skills().level_of(id) < to)
        .collect();
    if floors.is_empty() {
        return Ok(());
    }
    let character = b.me().id_player;
    let call = super::jobs::skill_floors(sa.addr, &sa.token, character, &floors);
    tokio::pin!(call);
    for _ in 0..1500 {
        tokio::select! {
            r = &mut call => {
                if let Err(e) = r {
                    tracing::debug!(target: "playerbots", "{}: no skill floors: {e:#}", b.me().name);
                }
                return Ok(());
            }
            r = b.run_frames(4) => r?,
        }
    }
    Ok(())
}

/// Grants the pieces of the bot's kit it has not got ([`super::kit::missing`]) and tops up its penya, the bot playing on while the
/// call waits. Not when the bag has no room for them all (the next level-up asks again; the shop trips sell the old gear).
/// Grants the shop gear of [`super::shop::catch_up_gear`] (no penya; the kit's admin grant, its own idempotency prefix).
async fn grant_catch_up(
    b: &mut Bot,
    sa: &super::shop::ShopAccess,
    p: &Personality,
    job: u32,
    level: u32,
    stats: &BrainStats,
) -> Result<(), BotError> {
    let me = super::shop::Me {
        level,
        sex: b.config().character.sex,
        job,
        archetype: p.archetype,
        hp_max: b.fight().vitals.hp_max_seen.max(1),
    };
    let gear = super::shop::catch_up_gear(b, me, &sa.table);
    if gear.is_empty() || b.items.empty_slots() < gear.len() {
        return Ok(());
    }
    let pieces: Vec<super::kit::Piece> = gear
        .iter()
        .map(|(item, part)| super::kit::Piece {
            item: *item,
            part: *part,
            upgrade: 0,
            element: None,
            piercing: Vec::new(),
        })
        .collect();
    let (id, name) = (b.me().id_player, b.me().name.clone());
    let call = super::kit::grant_as(
        sa.addr,
        &sa.token,
        id,
        &name,
        &pieces,
        &[],
        0,
        "catchup",
        "playerbot: the shop gear of its level (catch-up)",
    );
    tokio::pin!(call);
    for _ in 0..1500 {
        tokio::select! {
            r = &mut call => {
                match r {
                    Ok(()) => {
                        stats.kit_pieces.fetch_add(pieces.len() as u64, Ordering::Relaxed);
                        tracing::debug!(target: "playerbots", "{name}: shop gear of level {level}: {} pieces", pieces.len());
                    }
                    Err(e) => tracing::warn!(target: "playerbots", "{name}: no catch-up gear: {e:#}"),
                }
                return Ok(());
            }
            r = b.run_frames(4) => r?,
        }
    }
    Ok(())
}

async fn grant_kit(
    b: &mut Bot,
    sa: &super::shop::ShopAccess,
    p: &Personality,
    job: u32,
    level: u32,
    from: u32,
    stats: &BrainStats,
) -> Result<(), BotError> {
    let me = b.me().id_player;
    let kit = {
        let rows: Vec<&crate::bot::assets::ItemRow> = b.shared.items().collect();
        // the character's own sex (a stored personality's may differ from an older character's)
        let p = Personality {
            sex: b.config().character.sex,
            ..*p
        };
        super::kit::kit(&rows, &p, job, level, u64::from(me), from)
    };
    let missing = super::kit::missing(b, &kit, job, p.archetype);
    let gold = u64::try_from(b.items.gold()).unwrap_or(0);
    let top_up = kit.gold.saturating_sub(gold);
    let pills = if kit.pieces.is_empty() {
        Vec::new()
    } else {
        kit_pills(b)
    };
    if missing.is_empty() && top_up == 0 && pills.is_empty() {
        return Ok(());
    }
    if b.items.empty_slots() < missing.len() + pills.len() {
        tracing::debug!(target: "playerbots", "{}: no room for its kit ({} pieces)", b.me().name, missing.len());
        return Ok(());
    }
    let name = b.me().name.clone();
    let call = super::kit::grant(sa.addr, &sa.token, me, &name, &missing, &pills, top_up);
    tokio::pin!(call);
    for _ in 0..1500 {
        tokio::select! {
            r = &mut call => {
                match r {
                    Ok(()) => {
                        stats.kits.fetch_add(u64::from(!missing.is_empty()), Ordering::Relaxed);
                        stats.kit_heals.fetch_add(pills.iter().map(|(_, n)| u64::from(*n)).sum(), Ordering::Relaxed);
                        stats.kit_pieces.fetch_add(missing.len() as u64, Ordering::Relaxed);
                        tracing::debug!(target: "playerbots", "{name}: kit of level {level}: {} pieces, {top_up} penya", missing.len());
                    }
                    Err(e) => tracing::warn!(target: "playerbots", "{name}: no kit: {e:#}"),
                }
                return Ok(());
            }
            r = b.run_frames(4) => r?,
        }
    }
    Ok(())
}

/// Grants the pieces of the bot's look ([`super::fashion`]) it has not got at all (worn or in the bag), the bot playing on while the
/// call waits. Not when the bag has no room for them.
async fn grant_look(
    b: &mut Bot,
    sa: &super::shop::ShopAccess,
    look: &[u32],
    stats: &BrainStats,
) -> Result<(), BotError> {
    let have: Vec<u32> = b.items.all().map(|it| it.item_id()).collect();
    let want: Vec<u32> = look.iter().copied().filter(|i| !have.contains(i)).collect();
    let missing = super::fashion::pieces(&want, &|id| b.shared.item(id).and_then(|r| r.parts));
    if missing.is_empty() {
        return Ok(());
    }
    if b.items.empty_slots() < missing.len() {
        tracing::debug!(target: "playerbots", "{}: no room for its fashion ({} pieces)", b.me().name, missing.len());
        return Ok(());
    }
    let me = b.me().id_player;
    let name = b.me().name.clone();
    let call = super::kit::grant_as(
        sa.addr,
        &sa.token,
        me,
        &name,
        &missing,
        &[],
        0,
        "fashion",
        "playerbot: its fashion",
    );
    tokio::pin!(call);
    for _ in 0..1500 {
        tokio::select! {
            r = &mut call => {
                match r {
                    Ok(()) => {
                        stats.fashion_pieces.fetch_add(missing.len() as u64, Ordering::Relaxed);
                        tracing::debug!(target: "playerbots", "{name}: fashion: {} pieces", missing.len());
                    }
                    Err(e) => tracing::warn!(target: "playerbots", "{name}: no fashion: {e:#}"),
                }
                return Ok(());
            }
            r = b.run_frames(4) => r?,
        }
    }
    Ok(())
}

/// The pills of the bot's kit it should be granted (session 45): the bag topped up to [`super::kit::KIT_HEALS`] heals of a third
/// of its HP ([`super::kit::kit_heal`]) when it has fewer than half of them; empty otherwise. The HP is the most the bot has
/// seen: right after a raise it can be low, and a later look (every [`SHOP_LOOK_FRAMES`]) brings the bigger pill.
fn kit_pills(b: &Bot) -> Vec<(u32, u32)> {
    let hp_max = b.fight().vitals.hp_max_seen;
    let useful = super::gear::heals(b)
        .iter()
        .filter(|(_, hp, _)| *hp >= hp_max / 3)
        .map(|(_, _, n)| n)
        .sum::<i64>();
    if hp_max <= 0 || useful >= super::kit::KIT_HEALS / 2 {
        return Vec::new();
    }
    let rows: Vec<&crate::bot::assets::ItemRow> = b.shared.items().collect();
    super::kit::kit_heal(&rows, hp_max)
        .map(|id| {
            (
                id,
                u32::try_from(super::kit::KIT_HEALS - useful).unwrap_or(0),
            )
        })
        .into_iter()
        .collect()
}

/// Frames before gear the server did not put on is tried again (2 minutes).
const GEAR_RETRY_FRAMES: u64 = 60 * 120;

/// Stat points sent in one round at most, a round [`STAT_BURST_FRAMES`] long: 20 messages a second, well inside the server's
/// per-client bucket (`net.client_msgs_per_sec` 60, burst 120). A burst of 400 emptied it and the server dropped the bot's next
/// messages, its party accept too (session 46).
pub(super) const STAT_BURST: i32 = 10;
/// The length of a stat point round.
pub(super) const STAT_BURST_FRAMES: u64 = 30;

/// Frames between two buffs a bot casts on itself (the casting motion; the probe of 2026-12-06 cast ten cheers 200 frames apart, all
/// taken).
pub(super) const BUFF_GAP_FRAMES: u64 = 90;

/// Tries of one buff in a row when the server refuses it without a reason.
const BUFF_TRIES: u32 = 3;

/// Refreshers a caster drinks in one fight at most.
const MAX_SIPS_PER_FIGHT: u32 = 10;

/// Drinks a refresher when the MP is below 40 % of the most it has seen, and a vital drink for the FP; `true` when it drank.
/// A Heal on `target` refused with a reason (session 46: one refusal parked Heal for 3 minutes and the Ringmaster stopped
/// healing): the line of sight blocked, it walks up to the target; no MP, it drinks; either way Heal is wanted again in a few
/// seconds. The cool-down: again next round. Another reason (the weapon) parks it as any skill.
async fn heal_refused(
    b: &mut Bot,
    texts: &[i32],
    skill: u32,
    target: u32,
    refused: &mut super::skills::Refusals,
) -> Result<(), BotError> {
    use flyff_common::defs::text::{
        TID_GAME_BLOCKTARGETING, TID_GAME_REQMP, TID_GAME_SKILLWAITTIME,
    };
    let told = |t: u32| texts.contains(&(t as i32));
    if told(TID_GAME_SKILLWAITTIME) {
        return Ok(());
    }
    if told(TID_GAME_BLOCKTARGETING) {
        if let Some(at) = b.world().pos_of(target) {
            match b.walk_to(at, WalkMode::Click, 2.0).await {
                Ok(_) => {}
                Err(e) if matches!(e.kind, BotErrorKind::Timeout(_)) => {}
                Err(e) => return Err(e),
            }
        }
        refused.note_for(skill, b.frame(), HEAL_RETRY_FRAMES);
        return Ok(());
    }
    if told(TID_GAME_REQMP) {
        let v = &b.fight().vitals;
        let want = v.mp_max_seen - v.mp.unwrap_or(0);
        if let Some(obj) = super::gear::drink_for(b, super::gear::Pool::Mp, want) {
            b.use_item(obj).await?;
        }
        refused.note_for(skill, b.frame(), HEAL_RETRY_FRAMES);
        return Ok(());
    }
    refused.note(skill, b.frame());
    Ok(())
}

/// A Heal refused for its line of sight or MP is tried again after this (5 s).
const HEAL_RETRY_FRAMES: u64 = 5 * 60;

async fn drink_up(b: &mut Bot) -> Result<bool, BotError> {
    use super::gear::Pool;
    let mut drank = false;
    for pool in [Pool::Mp, Pool::Fp] {
        let v = &b.fight().vitals;
        let (now, max) = match pool {
            Pool::Mp => (v.mp, v.mp_max_seen),
            Pool::Fp => (v.fp, v.fp_max_seen),
        };
        let Some(now) = now else { continue };
        if max <= 0 || now * 10 >= max * 4 {
            continue;
        }
        if let Some(obj) = super::gear::drink_for(b, pool, max - now) {
            b.use_item(obj).await?;
            drank = true;
        }
    }
    Ok(drank)
}

/// What the bot can do for its party this round ([`super::party::Support`]): its role and the support skills it may cast now; the
/// buffs only while its MP is above [`super::party::BUFF_MP`] (the rest is kept for heals).
pub(super) fn support(
    b: &Bot,
    p: &Personality,
    level: u32,
    refused: &super::skills::Refusals,
) -> super::party::Support {
    use flyff_common::defs::skill::{
        SI_ASS_CHEER_CIRCLEHEALING, SI_ASS_HEAL_HEALING, SI_ASS_HEAL_RESURRECTION,
    };
    let role = super::party::Role::of(p.archetype);
    let v = &b.fight().vitals;
    let mp_ok = match v.mp {
        Some(mp) if v.mp_max_seen > 0 => mp as f32 >= super::party::BUFF_MP * v.mp_max_seen as f32,
        _ => true,
    };
    let assist = role == super::party::Role::Support;
    super::party::Support {
        role,
        heal: super::skills::heal_skill(b, refused),
        circle: assist
            .then(|| super::skills::known(b, SI_ASS_CHEER_CIRCLEHEALING, refused))
            .flatten(),
        rez: super::skills::known(b, SI_ASS_HEAL_RESURRECTION, refused),
        buffs: if mp_ok {
            super::skills::party_buffs(b, level, p.archetype, refused)
        } else {
            Vec::new()
        },
        knows_heal: b.skills().slot_of(SI_ASS_HEAL_HEALING).is_some(),
        heal_size: b.heal_size(SI_ASS_HEAL_HEALING),
    }
}

/// The frames after a weapon swap before the cast ([`hold_for`]).
const HOLD_SETTLE_FRAMES: u64 = 12;

/// Puts on the weapon `skill` must be cast with ([`super::skills::weapon_for`]: a Billposter's cheer stick for Heal, Resurrection
/// and its cheers), from the bag; `true` when the bot holds the right one now (or the skill needs none).
pub(super) async fn hold_for(b: &mut Bot, skill: u32) -> Result<bool, BotError> {
    let Some(w) = super::skills::weapon_for(skill) else {
        return Ok(true);
    };
    for _ in 0..BUFF_TRIES {
        if super::gear::held_kind3(b) == Some(w) {
            return Ok(true);
        }
        let Some(obj) = super::gear::bag_weapon(b, w) else {
            return Ok(false);
        };
        b.equip(obj).await?;
        if super::gear::held_kind3(b) == Some(w) {
            // a cast sent at once after the swap is refused without a word (the test: every party cheer went out twice)
            b.run_frames(HOLD_SETTLE_FRAMES).await?;
        } else {
            // an equip during a motion is ignored without a word
            b.run_frames(BUFF_GAP_FRAMES).await?;
        }
    }
    Ok(super::gear::held_kind3(b) == Some(w))
}

/// Back to the fighting weapon (and the shield of a shield build) after a cast with another one: a Billposter's stick. Nothing when
/// they are on.
pub(super) async fn back_to_fight(b: &mut Bot, a: Archetype) -> Result<(), BotError> {
    if let Some(main) = super::gear::fight_weapon(b, a) {
        for _ in 0..BUFF_TRIES {
            if b.items.equip_id(super::gear::PARTS_RWEAPON) == Some(main)
                || b.items.get(main).is_none()
            {
                break;
            }
            b.equip(main).await?;
            if b.items.equip_id(super::gear::PARTS_RWEAPON) != Some(main) {
                b.run_frames(BUFF_GAP_FRAMES).await?;
            }
        }
    }
    if b.items.equip_id(super::gear::PARTS_SHIELD).is_none()
        && let Some(sh) = super::gear::bag_shield(b, a)
    {
        for _ in 0..BUFF_TRIES {
            if b.items.equip_id(super::gear::PARTS_SHIELD) == Some(sh) || b.items.get(sh).is_none()
            {
                break;
            }
            b.equip(sh).await?;
            if b.items.equip_id(super::gear::PARTS_SHIELD) != Some(sh) {
                b.run_frames(BUFF_GAP_FRAMES).await?;
            }
        }
    }
    Ok(())
}

/// Casts up to `max` of the bot's own missing buffs (the masteries, the Assists' cheers), with the weapon each needs put on
/// and the fighting weapon (and shield) put back after; `true` when it cast one.
async fn self_buffs(
    b: &mut Bot,
    p: &Personality,
    stats: &BrainStats,
    level: u32,
    refused: &mut super::skills::Refusals,
    max: usize,
) -> Result<bool, BotError> {
    let mut cast = 0usize;
    // its own buffs (the masteries, the Assists' cheers), again when one ran out (the user, 2026-12-06)
    // a buff that needs another weapon (the Billposter's cheers: a stick) is cast with that one put on, and the weapon of the fight
    // goes back on after
    let main = super::gear::fight_weapon(b, p.archetype);
    // the shield worn beside it: a cheer stick is two-handed (v6 `dwHanded`), so putting it on takes the shield off (the user,
    // 2026-12-08: "billposters are missing their shields"); it goes back on after
    let shield = b.items.equip_id(super::gear::PARTS_SHIELD);
    // a stick still in hand from an earlier swap goes back to the fighting weapon too
    let mut swapped = main.is_some() && b.items.equip_id(super::gear::PARTS_RWEAPON) != main;
    for (buff, weapon) in super::skills::missing_buffs(b, level, p.archetype, refused)
        .into_iter()
        .take(max)
    {
        if let Some(w) = weapon
            && super::gear::held_kind3(b) != Some(w)
        {
            let Some(obj) = super::gear::bag_weapon(b, w) else {
                continue;
            };
            b.equip(obj).await?;
            swapped = true;
            if super::gear::held_kind3(b) != Some(w) {
                continue;
            }
        }
        // a silent refusal (a motion still running, a hit taken) is tried again at once, after a pause: before, it waited for the next
        // fight and the full set took minutes (the user, 2026-12-06)
        for _ in 0..BUFF_TRIES {
            let r = b.use_skill_on_self(buff).await?;
            if r.accepted() {
                bump(&stats.buffs_cast);
                cast += 1;
                // the cast's motion: a cast sent during it is refused without a word
                b.run_frames(BUFF_GAP_FRAMES).await?;
                break;
            }
            if !r.texts.is_empty() {
                // a told reason (the weapon, MP): left alone for a while
                refused.note(buff, b.frame());
                break;
            }
            b.run_frames(BUFF_GAP_FRAMES).await?;
        }
    }
    // back to the fighting weapon, until it is in hand: an equip sent while the last cast's motion runs is ignored without a word
    if swapped && let Some(main) = main {
        for _ in 0..BUFF_TRIES {
            if b.items.equip_id(super::gear::PARTS_RWEAPON) == Some(main)
                || b.items.get(main).is_none()
            {
                break;
            }
            b.equip(main).await?;
            if b.items.equip_id(super::gear::PARTS_RWEAPON) != Some(main) {
                b.run_frames(BUFF_GAP_FRAMES).await?;
            }
        }
        if let Some(sh) = shield {
            for _ in 0..BUFF_TRIES {
                if b.items.equip_id(super::gear::PARTS_SHIELD) == Some(sh)
                    || b.items.get(sh).is_none()
                {
                    break;
                }
                b.equip(sh).await?;
                if b.items.equip_id(super::gear::PARTS_SHIELD) != Some(sh) {
                    b.run_frames(BUFF_GAP_FRAMES).await?;
                }
            }
        }
    }
    Ok(cast > 0)
}

pub(super) async fn fight(
    b: &mut Bot,
    m: &MonsterView,
    p: &Personality,
    stats: &BrainStats,
    me: u32,
    level: u32,
    refused: &mut super::skills::Refusals,
) -> Result<bool, BotError> {
    // the fighting weapon in hand (a Billposter's stick goes back to the bag after its heals, revives and cheers)
    back_to_fight(b, p.archetype).await?;
    // MP and FP for the skills: a drink below 40 % (the user, 2026-12-06: the mages cast, then "stop all of a sudden" and hit
    // with the staff); the skills refused for want of them are tried again
    if drink_up(b).await? {
        bump(&stats.drinks);
        refused.clear();
    }
    // its own buffs before the fight; in a party they wait for the pauses between fights ([`self_buffs`] from party mode): the
    // party moved on while it stood casting them (the user, 2026-12-08: bots "wander off during a fight to cast buffs on
    // themself"; measured, a Billposter 12.7 s behind its party, up to 27 m off)
    if !super::party::in_party(b) {
        self_buffs(b, p, stats, level, refused, usize::MAX).await?;
    }
    // the weapon in hand decides: a wand shoots, a yoyo reaches further, the rest is melee
    let mut opts = super::gear::attack_opts(b);
    opts.within = Duration::from_secs(60);
    // and the best attack skill it has (using it is how it levels in v6)
    opts.skill = super::skills::pick(b, level, p.archetype, refused);
    // a Magician's damage is its bolts (the user, 2026-12-06: they cast once, then fought "like a mercenary" with the staff)
    opts.caster = matches!(p.archetype, Archetype::Psykeeper | Archetype::Elementor);
    let seq0 = b.fight().seq();
    let heal = super::skills::heal_skill(b, refused);
    // a party's healer leaves the fight when a member (or itself) needs Heal: party mode heals, then sends it back (session 46,
    // the user: Ringmasters "dont heal"; measured, it fought on while the player fell to 14 %)
    opts.heal_watch = heal.and_then(|_| super::party::heal_watch(b, p.archetype));
    let hp_max = b.fight().vitals.hp_max_seen.max(1);
    // with food in the bag: eat when the HP falls low (a noob later than the others) and fight on
    let eat_at = (hp_max as f32 * if p.kind == Kind::Noob { 0.25 } else { 0.4 }) as i32;
    // without: a pro or casual breaks off a fight that goes badly; a noob fights on, and so does every member of a party: it
    // follows its leader into the fight, giants too, and its healer and the leader decide (the user, 2026-12-09: "they shouldnt
    // flee in parties ... it basically just becomes follow the leader")
    let break_at = (p.kind != Kind::Noob && !super::party::in_party(b))
        .then_some((hp_max as f32 * p.rest_below * 0.5) as i32);
    let mut pos = m.pos;
    let mut out;
    let mut meals = 0;
    let mut casts = 0;
    let mut swings = 0u64;
    let mut frames = 0u64;
    let mut sips = 0;
    // every heal on its cooldown (a pill's 10 s with only pills in the bag): it fights on until this frame, then eats (session 45:
    // standing still for the cooldown cost more deaths at 70+ than it saved)
    let mut hold_until = 0u64;
    let within = opts.within;
    loop {
        let holding = b.frame() < hold_until;
        let food =
            (heal.is_some() || super::gear::heal_count(b) > 0) && meals < MAX_MEALS_PER_FIGHT;
        opts.stop_at_hp = if holding {
            None
        } else if food {
            Some(eat_at)
        } else {
            break_at
        };
        opts.within = if holding {
            Duration::from_millis((hold_until - b.frame()) * 1000 / 60)
        } else {
            within
        };
        // a caster drinks in the fight too: one fight of bolts empties the bar (measured: 113 drinks between fights and still dry)
        let mp_max = b.fight().vitals.mp_max_seen;
        opts.stop_at_mp = (opts.caster
            && sips < MAX_SIPS_PER_FIGHT
            && super::gear::drink_count(b, super::gear::Pool::Mp) > 0)
            .then_some(mp_max / 4);
        out = b.attack_until_dead(m.id, pos, opts).await?;
        casts += out.casts;
        swings += u64::from(out.swings);
        frames += out.frames;
        if out.low_mp {
            sips += 1;
            let mp = b.fight().vitals.mp.unwrap_or(0);
            if let Some(obj) = super::gear::drink_for(b, super::gear::Pool::Mp, mp_max - mp) {
                b.use_item(obj).await?;
                bump(&stats.drinks);
            }
            pos = out.last_pos;
            continue;
        }
        if holding && out.timed_out && !out.killed && !out.died {
            pos = out.last_pos;
            continue;
        }
        if !(out.retreated && food) {
            break;
        }
        // an Assist casts Heal on itself; the others (and a refused Heal) eat
        if let Some(h) = heal
            && b.use_skill_on_self(h).await?.accepted()
        {
            meals += 1;
            bump(&stats.skill_casts);
        } else {
            if super::gear::heal_for(b, 0).is_none()
                && let Some(w) = super::gear::heal_wait(b)
            {
                hold_until = b.frame() + w + 1;
                pos = out.last_pos;
                continue;
            }
            meals += 1;
            let hp = b.fight().vitals.hp.unwrap_or(hp_max);
            if let Some(obj) = super::gear::heal_for(b, hp_max - hp) {
                b.use_item(obj).await?;
                bump(&stats.healed);
            }
        }
        pos = out.last_pos;
    }
    // the skill was sent and only refused: left alone for a while
    if let Some(sk) = opts.skill
        && casts > 0
    {
        let used = b
            .skills()
            .uses
            .iter()
            .filter(|u| u.seq > seq0 && u.caster == me_obj(b) && u.skill_id == sk)
            .count();
        stats.skill_casts.fetch_add(used as u64, Ordering::Relaxed);
        if used == 0 && b.skills().cleared_after(seq0) > 0 {
            refused.note(sk, b.frame());
            bump(&stats.skills_parked);
        }
    }
    // the measurement: what it sent, what the server resolved
    {
        let me_o = me_obj(b);
        let (mut hits, mut misses, mut damage) = (0u64, 0u64, 0u64);
        for h in b
            .fight()
            .dealt
            .iter()
            .filter(|h| h.seq > seq0 && h.attacker == me_o)
        {
            hits += 1;
            if h.damage == 0 {
                misses += 1;
            }
            damage += u64::from(h.damage);
        }
        if out.stuck || out.timed_out {
            let here = b.pos().unwrap_or(out.last_pos);
            let on_it = b
                .fight()
                .dealt
                .iter()
                .filter(|h| h.seq > seq0 && h.attacker == me_o && h.defender == m.id)
                .count() as u64;
            let f = FailedFight {
                bot: me,
                level,
                job: u32::try_from(b.skills().job).unwrap_or(0),
                monster: m.id,
                me_obj: me_o,
                prop: m.prop,
                monster_level: m.level,
                flying: m.flying,
                stuck: out.stuck,
                sent: swings + u64::from(casts),
                casts: u64::from(casts),
                skill: opts.skill,
                texts: b
                    .fight()
                    .texts
                    .iter()
                    .filter(|(sq, _)| *sq > seq0)
                    .map(|(_, t)| *t)
                    .collect(),
                others_hits: b
                    .fight()
                    .others
                    .iter()
                    .filter(|(mid, _)| **mid == m.id)
                    .count() as u64,
                any_hits: b
                    .fight()
                    .dealt
                    .iter()
                    .filter(|h| h.seq > seq0 && h.attacker == me_o)
                    .count() as u64,
                weapon: b
                    .items
                    .equipped_at(super::gear::PARTS_RWEAPON)
                    .map(|w| w.item_id()),
                hits: on_it,
                dist: dist(here, out.last_pos),
                dy: out.last_pos.y - here.y,
                at: here,
                frames,
            };
            if let Ok(mut l) = stats.failed_fights.lock() {
                if l.len() >= STUCK_LOG {
                    l.remove(0);
                }
                l.push(f);
            }
        }
        if let Ok(mut t) = stats.tally.lock() {
            let e = t.entry(me).or_default();
            e.archetype = Some(p.archetype);
            e.job = u32::try_from(b.skills().job).unwrap_or(0);
            e.level = level;
            e.fights += 1;
            e.kills += u64::from(out.killed);
            e.failed += u64::from(out.stuck || out.timed_out);
            e.swings += swings;
            e.casts += u64::from(casts);
            e.hits += hits;
            e.misses += misses;
            e.damage += damage;
            e.frames += frames;
            e.meals += u64::from(meals);
            let h = super::gear::heals(b);
            e.heals = h.iter().map(|(_, _, n)| n).sum();
            e.heal_hp = h.last().map_or(0, |(_, hp, _)| *hp);
            e.hp_max = hp_max;
        }
    }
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
