//! What the parts of the crate share, and the seam between body and brain ([`View`] in, [`Actions`] out, [`Brain`]).
//!
//! Plain data. What only one part needs lives in that part. Ids of monsters and items are the loaded data's
//! (`GameData::mover`, `GameData::item`), never written into bot code.

use flyff_common::{CharacterId, ObjId, WorldId};
use serde::{Deserialize, Serialize};

// ---- who a bot is ----

/// A bot's number, from 0. Everything that makes it a person follows from it.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct BotIndex(pub u32);

/// How a bot plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Personality {
    /// Slow, rests late, hunts below its level.
    Noob,
    /// Plays normally.
    Casual,
    /// Quick, rests early, hunts at its level or above.
    Pro,
}

/// Who a bot is: the same for the same index at every start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// Its number.
    pub index: BotIndex,
    /// Its character's name.
    pub name: String,
    /// 0 male, 1 female (as in upstream's `CreateCharacterRequest`).
    pub sex: u8,
    /// How it plays.
    pub personality: Personality,
}

// ---- where ----

/// A point of a world, metres. Without a height: the server walks its players on the ground.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// The world.
    pub world: WorldId,
    /// East.
    pub x: f32,
    /// North.
    pub z: f32,
}

impl Place {
    /// The distance to `other` in metres, height ignored; `None` in another world.
    pub fn distance(self, other: Place) -> Option<f32> {
        (self.world == other.world).then(|| (self.x - other.x).hypot(self.z - other.z))
    }
}

/// A rectangle of a world, metres: `x1 <= x2`, `z1 <= z2`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    /// The world.
    pub world: WorldId,
    /// West edge.
    pub x1: f32,
    /// South edge.
    pub z1: f32,
    /// East edge.
    pub x2: f32,
    /// North edge.
    pub z2: f32,
}

/// A hunting ground: where one kind of monster lives.
#[derive(Clone, Debug, PartialEq)]
pub struct Ground {
    /// The monster (`MoverProp` id).
    pub monster: u32,
    /// The monster's name, for logs and reports.
    pub name: String,
    /// The monster's level.
    pub level: u32,
    /// Its monsters attack first.
    pub aggressive: bool,
    /// Where they spawn.
    pub area: Area,
    /// A point in the area to walk to. Not always its middle: that may be inside a rock.
    pub entry: Place,
    /// Monsters a minute it gives when it is hunted bare.
    pub supply: f32,
    /// How many bots it holds.
    pub room: u32,
}

// ---- what a bot sees ----

/// What a bot sees in one tick. The body fills it from the server's messages; the brain only reads it.
///
/// Everything in it is in the bot's own world and gone from it when out of the bot's sight.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// The game tick (15 a second). All waiting is counted in it, never on a wall clock.
    pub tick: u64,
    /// The bot itself.
    pub me: Me,
    /// The living monsters around it (no NPCs, no pets).
    pub monsters: Vec<Monster>,
    /// The other players around it, bots and real ones alike.
    pub players: Vec<Player>,
    /// The items and penya on the ground around it.
    pub items: Vec<GroundItem>,
    /// Actions taken and not ended yet. Look here before asking again.
    pub pending: Vec<Action>,
    /// Actions that ended since the brain was last asked. Each action the body takes ends here exactly once, unless the
    /// bot leaves the world first (see [`Brain`]).
    pub ended: Vec<Ended>,
}

/// The bot itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Me {
    /// Its object id (a new one at every login).
    pub id: ObjId,
    /// Where it is.
    pub place: Place,
    /// Its height there, for route finding.
    pub y: f32,
    /// It lies dead until it revives.
    pub dead: bool,
    /// HP.
    pub hp: Gauge,
    /// MP.
    pub mp: Gauge,
    /// FP.
    pub fp: Gauge,
    /// Its level.
    pub level: u32,
    /// The EXP inside this level.
    pub exp: i64,
    /// The server's `/ExpUpStop` is on for it (the mode bit). That stops the EXP from monsters only on a server with
    /// `features.exp_stop`, which is off by default: without it the bit is set and the EXP goes on.
    pub exp_stopped: bool,
    /// Its stats, without equipment and buffs.
    pub stats: Stats,
    /// Stat points not spent yet.
    pub stat_points: u32,
    /// Penya.
    pub gold: u32,
    /// What it carries and wears.
    pub bag: Vec<BagItem>,
}

/// A value and its maximum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gauge {
    /// Now.
    pub now: i32,
    /// At most.
    pub max: i32,
}

/// The four stats, or points for them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Strength.
    pub str: u32,
    /// Stamina.
    pub sta: u32,
    /// Dexterity.
    pub dex: u32,
    /// Intelligence.
    pub int: u32,
}

/// A stack in the bag, or a worn item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BagItem {
    /// Names this stack in requests (the server's storage id). Not a slot, and not the item's kind.
    pub storage_id: u32,
    /// What it is (`ItemProp` id).
    pub item: u32,
    /// How many.
    pub count: u32,
    /// It is worn.
    pub worn: bool,
}

/// A living monster.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monster {
    /// Its object id.
    pub id: ObjId,
    /// What it is (`MoverProp` id).
    pub kind: u32,
    /// Its level, from the data.
    pub level: u32,
    /// Where it is now, as far as the server's movement messages tell.
    pub place: Place,
    /// It attacks first.
    pub aggressive: bool,
    /// The player it last traded hits with, the bot itself included; `None`: nobody seen fighting it.
    pub fighting: Option<ObjId>,
}

/// Another player.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    /// The avatar's object id.
    pub id: ObjId,
    /// The character: tells bots from real players, for those who know the bots' characters.
    pub character: CharacterId,
    /// Its name.
    pub name: String,
    /// Its level.
    pub level: u32,
    /// Where it is now, as far as the server's movement messages tell.
    pub place: Place,
    /// It lies dead.
    pub dead: bool,
}

/// An item or penya on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundItem {
    /// Its object id.
    pub id: ObjId,
    /// What it is (`ItemProp` id; penya is an item too).
    pub item: u32,
    /// Where it lies.
    pub place: Place,
}

// ---- what a bot can do ----

/// One thing the brain asks of the body.
///
/// - **One at a time:** `Walk`, `Follow`, `PickUp` and `Attack`. A later one takes the place of the pending one, which
///   ends as [`End::Replaced`]. A swing that has begun may still land after that.
/// - **Beside them:** `UseItem`, `SpendPoints`, `Revive` and `StopExp` replace nothing and are never replaced.
/// - **Asked again:** an action equal to a pending one is not taken a second time. It is not sent, replaces nothing and
///   gets no end of its own; the pending one goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Walk in a straight line to a point of the bot's world. Around obstacles: one leg of the route at a time.
    Walk {
        /// East.
        x: f32,
        /// North.
        z: f32,
    },
    /// Walk to a monster or player and stop `range` metres from it.
    Follow {
        /// Whom.
        target: ObjId,
        /// Where to stop.
        range: f32,
    },
    /// One melee swing at a monster in reach. A fight is one after the other.
    Attack {
        /// The monster.
        target: ObjId,
    },
    /// Walk to an item on the ground and pick it up.
    PickUp {
        /// The [`GroundItem::id`].
        item: ObjId,
    },
    /// Use an item of the bag: eat, drink, put on.
    UseItem {
        /// The [`BagItem::storage_id`].
        storage_id: u32,
    },
    /// Spend stat points: this many on each stat.
    SpendPoints(Stats),
    /// Dead: revive at the lodestar.
    Revive,
    /// Bring [`Me::exp_stopped`] to this value (what it does and when it works: there). The server's `/ExpUpStop` only
    /// toggles, so the body sends it only when the value differs; else the action is [`End::Done`] at once. While one
    /// is pending, one for the other value ends as [`End::Refused`] at once: two toggles would cancel each other.
    StopExp(bool),
}

/// How an action ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// It happened, or it was so already.
    Done,
    /// The server said no, or the body could not send it (the target is gone, for example).
    Refused,
    /// Nothing came of it in time. The server refuses much without a word.
    TimedOut,
    /// A later action took its place (which ones do: [`Action`]).
    Replaced,
}

/// An action that ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ended {
    /// The action, as it was asked for.
    pub action: Action,
    /// How it ended.
    pub end: End,
}

// ---- the seam ----

/// The most actions of one bot in one tick.
pub const MAX_ACTIONS: usize = 4;

/// What a brain wants done this tick, in order: at most [`MAX_ACTIONS`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Actions(Vec<Action>);

impl Actions {
    /// Nothing this tick.
    pub fn none() -> Self {
        Self::default()
    }

    /// One action.
    pub fn one(action: Action) -> Self {
        Self(vec![action])
    }

    /// Adds an action. `false`: the tick is full and the action was not taken; ask again next tick.
    #[must_use]
    pub fn push(&mut self, action: Action) -> bool {
        let room = self.0.len() < MAX_ACTIONS;
        if room {
            self.0.push(action);
        }
        room
    }

    /// The actions, in order.
    pub fn as_slice(&self) -> &[Action] {
        &self.0
    }
}

/// A bot's brain, as whoever runs the bot sees it.
///
/// Asked once per tick while the bot is in the world. It must return at once: it never waits, sleeps, locks for long
/// or asks the server. What takes time is a state of its own, looked at again next tick.
///
/// A brain lives for one login. When the bot leaves the world, its pending actions are dropped without an end, and the
/// next login starts with a new brain and nothing pending.
pub trait Brain: Send {
    /// Looks at the view and says what to do now.
    fn step(&mut self, view: &View) -> Actions;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_distance_is_flat_and_within_one_world() {
        let at = |world, x, z| Place {
            world: WorldId(world),
            x,
            z,
        };
        assert_eq!(at(1, 10.0, 20.0).distance(at(1, 13.0, 24.0)), Some(5.0));
        assert_eq!(at(1, 10.0, 20.0).distance(at(2, 13.0, 24.0)), None);
    }

    #[test]
    fn a_tick_holds_a_few_actions_in_order() {
        let swing = |n| Action::Attack { target: ObjId(n) };
        let mut a = Actions::none();
        for n in 1..=4 {
            assert!(a.push(swing(n)), "action {n} of {MAX_ACTIONS}");
        }
        assert!(!a.push(swing(5)), "a fifth action was taken");
        assert_eq!(a.as_slice(), [1, 2, 3, 4].map(swing));
    }
}
