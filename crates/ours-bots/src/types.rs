//! What the parts of the crate share, and the seam between body and brain ([`View`] in, [`Actions`] out, [`Brain`]).
//!
//! Plain data. What only one part needs lives in that part. Ids of monsters and items are the loaded data's
//! (`GameData::mover`, `GameData::item`), never written into bot code.

use flyff_common::{CharacterId, ObjId, WorldId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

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

/// What a bot is meant to become, from level 1 on: one of nine builds, named after their second jobs. It says nothing
/// about the job it has now ([`Me::job`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Mercenary, then Blade.
    Blade,
    /// Mercenary, then Knight.
    Knight,
    /// Acrobat, then Ranger: a bow.
    Ranger,
    /// Acrobat, then Jester: a yoyo.
    Jester,
    /// Magician, then Psykeeper: a wand.
    Psykeeper,
    /// Magician, then Elementor: a staff.
    Elementor,
    /// Assist, then Billposter: knuckles.
    Billposter,
    /// Assist, then Ringmaster: a stick.
    Ringmaster,
    /// Also an Assist, then a Ringmaster, but all for its buffs: weak in a fight.
    FullAssist,
}

impl Class {
    /// All of them, in the order of the enum.
    pub const ALL: [Self; 9] = [
        Self::Blade,
        Self::Knight,
        Self::Ranger,
        Self::Jester,
        Self::Psykeeper,
        Self::Elementor,
        Self::Billposter,
        Self::Ringmaster,
        Self::FullAssist,
    ];

    /// Its name in settings and files (as serde writes it).
    pub fn key(self) -> &'static str {
        match self {
            Self::Blade => "blade",
            Self::Knight => "knight",
            Self::Ranger => "ranger",
            Self::Jester => "jester",
            Self::Psykeeper => "psykeeper",
            Self::Elementor => "elementor",
            Self::Billposter => "billposter",
            Self::Ringmaster => "ringmaster",
            Self::FullAssist => "full_assist",
        }
    }
}

/// How many bots there are of each class, as weights: a class gets its weight out of the sum of all. 0: none of it.
///
/// Not all of them are 0 when they come from the settings (`host::config`); whoever makes one by hand sees to that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shares([u32; Class::ALL.len()]);

impl Default for Shares {
    /// As many bots for each second job: a Full Assist becomes a Ringmaster too, so the two have the 12 of the others
    /// together.
    fn default() -> Self {
        Self(Class::ALL.map(|c| match c {
            Class::Ringmaster => 8,
            Class::FullAssist => 4,
            _ => 12,
        }))
    }
}

impl Shares {
    /// The weight of `class`.
    pub fn of(&self, class: Class) -> u32 {
        self.0.get(class as usize).copied().unwrap_or(0)
    }

    /// Changes the weight of `class`.
    pub fn set(&mut self, class: Class, weight: u32) {
        if let Some(w) = self.0.get_mut(class as usize) {
            *w = weight;
        }
    }

    /// The sum of all weights.
    pub fn total(&self) -> u32 {
        self.0.iter().sum()
    }
}

/// How the bots are dressed up beyond plain gear: costumes, and sets that are upgraded. Percentages, 0 to 100.
///
/// Whether a bot is one of them is told by its fixed number for the question
/// ([`luck`](crate::roster::classes::luck)): yes when that is **below** the percentage. So a chance that grows with the level
/// never takes from a bot what it had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finery {
    /// Some bots wear costumes.
    pub costumes: bool,
    /// How many of the bots below level 30.
    pub costumes_low: u32,
    /// How many at level 30 ...
    pub costumes_from: u32,
    /// ... rising evenly to this at level 69.
    pub costumes_to: u32,
    /// How many from level 70 on.
    pub costumes_high: u32,
    /// The sets of the grown bots are upgraded.
    pub upgrades: bool,
    /// How many of the level 120 bots have everything as high as it goes.
    pub maxed: u32,
}

impl Default for Finery {
    fn default() -> Self {
        Self {
            costumes: true,
            costumes_low: 3,
            costumes_from: 5,
            costumes_to: 20,
            costumes_high: 80,
            upgrades: true,
            maxed: 5,
        }
    }
}

impl Finery {
    /// How many of a hundred bots of `level` wear a costume; 0 when there are none.
    pub fn costume_chance(&self, level: u32) -> u32 {
        const FROM: u32 = 30;
        const TO: u32 = 69;
        match level {
            _ if !self.costumes => 0,
            0..FROM => self.costumes_low,
            FROM..=TO => {
                (self.costumes_from * (TO - level) + self.costumes_to * (level - FROM))
                    / (TO - FROM)
            }
            _ => self.costumes_high,
        }
    }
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
    /// What it is meant to become.
    pub class: Class,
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
    /// The townspeople around it, shopkeepers among them.
    pub npcs: Vec<Npc>,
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
    /// It sits, or is on its way down or up ([`Action::SitDown`]). A hit ends that.
    pub sitting: bool,
    /// HP.
    pub hp: Gauge,
    /// MP.
    pub mp: Gauge,
    /// FP.
    pub fp: Gauge,
    /// Its level.
    pub level: u32,
    /// Its job now (`JOB_*` of `flyff_common::defs::job`).
    pub job: u32,
    /// The skills of its job and of the jobs before it, those it has not learned yet too.
    pub skills: Vec<Skill>,
    /// Skill points not spent yet.
    pub skill_points: u32,
    /// What works on it now.
    pub buffs: Vec<Buff>,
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

/// A skill of the bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skill {
    /// Which (`SkillProp` id).
    pub skill: u32,
    /// The level it was raised to with skill points, without what gear adds. 0: not learned yet.
    pub level: u32,
}

/// Where a buff comes from. The ids of skills and items overlap, so [`Buff::id`] alone does not say what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuffKind {
    /// A skill, the bot's own or another player's: `id` is a `SkillProp` id.
    Skill,
    /// A used item: `id` is an `ItemProp` id.
    Item,
    /// A pet or a worn item. The bots have no use for these; `id` as the server tells it.
    Other,
}

/// Something that works on the bot for a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buff {
    /// What kind of thing `id` is.
    pub kind: BuffKind,
    /// Which.
    pub id: u32,
    /// The level it was cast at; 0 for what has none.
    pub level: u32,
    /// The tick it runs out in; `None`: it has no end, or the server did not tell one.
    pub until: Option<u64>,
}

/// What was made of a piece of gear. All 0: it is as the shops sell it.
///
/// The same on an item in the bag ([`BagItem::finish`]) and in what is asked for ([`Action::GiveFinished`]), so the two can be
/// compared.
///
/// Make one from [`Finish::plus`] or the default and the methods after it, never by naming all fields: then a new field later on
/// is nobody else's business.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Finish {
    /// The upgrade, `+N`: weapons and armour up to 10, jewellery up to 20.
    pub upgrade: u8,
    /// The element (`SAI79`): 0 none, 1 fire, 2 water, 3 electricity, 4 wind, 5 earth.
    pub element: u8,
    /// The element's level, up to 20; 0 without an element.
    pub element_level: u8,
    /// How many cards are in it: a suit takes 4, a shield or a weapon 10. Empty sockets do not count.
    pub cards: u8,
}

impl Finish {
    /// Upgraded to `+upgrade`, and nothing else.
    #[must_use]
    pub fn plus(upgrade: u8) -> Self {
        Self {
            upgrade,
            ..Self::default()
        }
    }

    /// The same with this element at this level.
    #[must_use]
    pub fn with_element(self, element: u8, element_level: u8) -> Self {
        Self {
            element,
            element_level,
            ..self
        }
    }

    /// The same with so many cards.
    #[must_use]
    pub fn with_cards(self, cards: u8) -> Self {
        Self { cards, ..self }
    }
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
    /// The part of the body it is on (`PARTS_*` of `flyff_common::defs::neuz`); `None` when it is not worn.
    pub part: Option<u32>,
    /// Its upgrade, element and cards.
    pub finish: Finish,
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

/// One of the townspeople.
#[derive(Clone, Debug, PartialEq)]
pub struct Npc {
    /// Its object id.
    pub id: ObjId,
    /// Who it is: its key in the loaded data (`character.inc`), which also says what it sells.
    pub key: Arc<str>,
    /// Where it stands.
    pub place: Place,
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
/// - **One at a time** ([`Action::is_exclusive`]): `Walk`, `Follow`, `PickUp`, `Attack`, `Shoot`, `WandAttack`,
///   `CastSkill`, `SitDown`, `StandUp` and `Teleport`. A later one takes the place of the pending one, which ends as
///   [`End::Replaced`]. A swing, shot, cast or teleport that has begun may still land after that.
/// - **Beside them:** `UseItem`, `Equip`, `TakeOff`, `SpendPoints`, `RaiseSkill`, `Buy`, `Sell`, `ChangeJob`, `Give`,
///   `GiveFinished`, `Revive` and `StopExp` replace nothing and are never replaced.
/// - **In the way of each other:** what a cast that has begun does not allow (every fight action, sitting down or up, `Equip`
///   and `TakeOff`) waits until it is over. While the bot sits, a walk or a fight action is [`End::Refused`] at once.
/// - **Not possible:** an action that ends as [`End::Refused`] at once, without being sent, replaces nothing.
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
    /// One melee swing at a monster in reach (`body::act::reach`); refused with a bow or a wand in hand. A fight is one
    /// after the other; which step of the weapon's combo it is, is the body's matter. Replaces the pending exclusive
    /// action.
    Attack {
        /// The monster.
        target: ObjId,
    },
    /// One shot with the bow in hand at a monster in reach (`body::act::reach`); it needs an arrow worn (retail
    /// takes it, this server does not yet). The bow is not drawn, as in the web client's auto-attack. [`End::Done`]: the arrow flies; it may still miss. Nobody checks that
    /// nothing is in between: the brain has to. Replaces the pending exclusive action.
    Shoot {
        /// The monster.
        target: ObjId,
    },
    /// One attack with the wand in hand (no skill) at a monster in reach; otherwise as `Shoot`. The wand is not charged, so
    /// it takes no MP: the server takes the wand's MP at charge 3 only (`wand_pays_mp`). Replaces the pending exclusive
    /// action.
    WandAttack {
        /// The monster.
        target: ObjId,
    },
    /// Cast a skill, once, at the level the bot has it. It does not walk there first, and out of reach
    /// (`body::act::reach`) it is [`End::Refused`]. [`End::Done`]: the cast is over and the bot can do the next thing. The
    /// server tells only its start, so the body times the end. A shot of the skill may still be on its way then, and nobody
    /// tells whether it did anything. Replaces the pending exclusive action.
    ///
    /// The server refuses it for want of MP or FP, the wrong weapon, a cooldown and more; the view shows no cooldowns. The
    /// body refuses a skill that needs the target's back (`AS_BACK`) or a point of the ground. As with `Shoot`, nobody
    /// checks that nothing is in between.
    CastSkill {
        /// The [`Skill::skill`].
        skill: u32,
        /// On whom: a monster, a player, or [`Me::id`] for the bot itself (a buff, a heal, a skill around it). A skill that
        /// only works on or around its caster goes there, whoever is named.
        target: ObjId,
    },
    /// Sit down: HP, MP and FP come back faster. The bot stays seated until `StandUp`, or until something hits it: that
    /// makes it stand at once ([`Me::sitting`] follows). Seated it can neither walk nor fight, so stand up first. Seated
    /// already: [`End::Done`] at once. Replaces the pending exclusive action: it stops a walk.
    SitDown,
    /// Stand up. [`End::Done`]: it stands, or stood already. Replaces the pending exclusive action, a `SitDown` too.
    StandUp,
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
    /// Put an item of the bag on. What it takes the place of goes into the bag, which needs a free slot for it. The server
    /// refuses it in the middle of a swing, so then the body asks again. Beside others: replaces nothing.
    ///
    /// The server chooses the part from the item and from what is worn; `body::act::goes_to` tells which one it will be. `part`
    /// says which one the brain counts on: the item on any other one is [`End::Refused`].
    ///
    /// - **A second weapon** of a Blade goes into the left hand, also when that is full. So the right hand's is never replaced:
    ///   [`Action::TakeOff`] it, the left one moves over by itself, and the new one goes to the left.
    /// - **A ring or an earring** goes on the second part when only the first is full, else on the first. So the second one is
    ///   replaced only after it was taken off.
    /// - **A weapon for both hands** takes the place of what is in both hands and of the shield: a free slot for each.
    Equip {
        /// The [`BagItem::storage_id`]. On `part` already: [`End::Done`] at once, it is never taken off by this.
        storage_id: u32,
        /// The part (`PARTS_*`), as in [`BagItem::part`].
        part: u32,
    },
    /// Take a worn item off, into a free slot of the bag. Without one: [`End::Refused`]. When the right hand's weapon goes, the
    /// left hand's takes its place. In the middle of a swing the body asks again, as for `Equip`. Beside others: replaces
    /// nothing.
    TakeOff {
        /// The [`BagItem::storage_id`]. Not worn: [`End::Done`] at once.
        storage_id: u32,
    },
    /// Buy from a shopkeeper near the bot, for penya. The body opens the shop's window for the first `Buy` or `Sell` and
    /// closes it after the last. `Buy`, `Sell`, `Give` and `GiveFinished` are done one after the other, in the order asked. Beside others:
    /// replaces nothing, but a bot that walks away from the shopkeeper meanwhile gets [`End::Refused`]. While the window is
    /// open, the server ignores a `UseItem`.
    ///
    /// The server sells at most one stack at once, and ignores a purchase within half a second of the last one. So the
    /// body buys stack by stack: 5 stacks take about 3 seconds.
    Buy {
        /// The [`Npc::id`].
        npc: ObjId,
        /// What (`ItemProp` id). Not in this shop: [`End::Refused`].
        item: u32,
        /// How many, at least 1. **Not all or none:** the server sells as many as the penya reaches for. [`End::Done`]: all
        /// of them. Else what was bought until then stays in the bag: count there.
        count: u32,
    },
    /// Sell to a shopkeeper near the bot; as with `Buy`. Beside others: replaces nothing.
    Sell {
        /// The [`Npc::id`].
        npc: ObjId,
        /// The [`BagItem::storage_id`]. Not of a worn item: [`End::Refused`].
        storage_id: u32,
        /// How many of the stack, at least 1; more than there are: all.
        count: u32,
    },
    /// Spend stat points: this many on each stat.
    SpendPoints(Stats),
    /// Spend skill points: raise one skill to a level. Beside others: replaces nothing. Several may be pending; each
    /// counts on the ones before it, for the points and for the skills it requires.
    ///
    /// The server refuses it when the character's level, a required skill or the points do not reach
    /// (`flyff_rules::skill::plan::validate_skill_plan`).
    RaiseSkill {
        /// The [`Skill::skill`].
        skill: u32,
        /// The level to bring it to, not the number of levels. There already: [`End::Done`] at once.
        level: u32,
    },
    /// The server changes the bot's job, as the job NPC does (its `/npcjob` line): from a Vagrant of level 15 or more to a
    /// first job, with stats and skills to be spent anew; or from a first job of level 60 to one of its second jobs, where stats
    /// and skills stay and new skill points come. Has it that job already: [`End::Done`] at once. Beside others: replaces nothing.
    ChangeJob {
        /// The job (`JOB_*`), as in [`Me::job`].
        job: u32,
    },
    /// The server gives the bot an item for nothing (its `/ci` line), stack by stack. Beside others: replaces nothing; in
    /// line with `Buy` and `Sell`. [`End::Refused`]: the bag is full, or there is no such item; what was given until then
    /// stays.
    Give {
        /// What (`ItemProp` id).
        item: u32,
        /// How many, at least 1.
        count: u32,
    },
    /// The server gives the bot one stack of an item for nothing, finished: upgraded, with an element and with cards in it (the
    /// admin console's grant). For gear, jewellery, costumes and anything that stacks. Beside others: replaces nothing; in
    /// line with `Buy`, `Sell` and `Give`.
    ///
    /// **All or nothing.** [`End::Done`]: it was given and is in [`Me::bag`]. [`End::Refused`]: nothing was given. The bag is
    /// full, there is no such item, or the server does not allow the item this finish or this count (more than a stack).
    ///
    /// **Never twice for one asking.** When no answer comes in time ([`End::TimedOut`]) it may have been given or not. Asked for
    /// again, equal in everything, it is the same request to the server, which gives it only if it had not yet. Once it was
    /// answered, asking again is a new one. Two equal rings are two askings, the second after the first has ended.
    ///
    /// **So look into the bag first, every time.** The request is not all that can be known:
    ///
    /// - A new login knows nothing of the old one's requests: what is asked for again there is given again.
    /// - The server remembers a request for ten minutes, and the last 4,096 of all. An unanswered one that is asked for again
    ///   later than that may be given twice.
    /// - The other way round: the unanswered ring did come, and a second equal one is asked for. That is taken for the first
    ///   request, and is [`End::Done`] without a new ring. The next look into the bag shows that one is still missing.
    ///
    /// **Costumes** and other items that were paid for stay for good: the item gets no end, and wearing it starts none. It is
    /// marked as paid for, as from a gift box. It is not bound, but one whose data says so binds when it is first worn.
    /// Awakenings, blessings, the gems of an ultimate weapon, pets and items with an end are not possible with this.
    GiveFinished {
        /// What (`ItemProp` id).
        item: u32,
        /// How many, from 1 to a stack.
        count: u32,
        /// Its upgrade, element and cards.
        finish: Finish,
        /// The card (`ItemProp` id) in each of the [`Finish::cards`] sockets, all the same; 0 without cards.
        card: u32,
    },
    /// The server puts the bot at a place (its `/teleport` line), in another world too, on whole metres (rounded).
    /// [`End::Done`]: it is there. Replaces the pending exclusive action.
    Teleport(Place),
    /// Dead: revive at the lodestar.
    Revive,
    /// Bring [`Me::exp_stopped`] to this value (what it does and when it works: there). The server's `/ExpUpStop` only
    /// toggles, so the body sends it only when the value differs; else the action is [`End::Done`] at once. While one
    /// is pending, one for the other value ends as [`End::Refused`] at once: two toggles would cancel each other.
    StopExp(bool),
}

impl Action {
    /// Of these only one is pending at a time: a later one takes the place of the one before it. The others go on beside
    /// them.
    pub fn is_exclusive(&self) -> bool {
        // every action is named: a new one has to be put on one of the two sides
        match self {
            Self::Walk { .. }
            | Self::Follow { .. }
            | Self::Attack { .. }
            | Self::Shoot { .. }
            | Self::WandAttack { .. }
            | Self::CastSkill { .. }
            | Self::SitDown
            | Self::StandUp
            | Self::Teleport(_)
            | Self::PickUp { .. } => true,
            Self::UseItem { .. }
            | Self::Equip { .. }
            | Self::TakeOff { .. }
            | Self::Buy { .. }
            | Self::Sell { .. }
            | Self::SpendPoints(_)
            | Self::RaiseSkill { .. }
            | Self::ChangeJob { .. }
            | Self::Give { .. }
            | Self::GiveFinished { .. }
            | Self::Revive
            | Self::StopExp(_) => false,
        }
    }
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

    /// The names are written into settings and files: a changed one would lose what is there.
    #[test]
    fn the_classes_and_their_names() {
        let keys = Class::ALL.map(Class::key);
        assert_eq!(
            keys,
            [
                "blade",
                "knight",
                "ranger",
                "jester",
                "psykeeper",
                "elementor",
                "billposter",
                "ringmaster",
                "full_assist"
            ]
        );
        for c in Class::ALL {
            assert_eq!(serde_json::to_value(c).unwrap(), c.key());
        }
    }

    #[test]
    fn each_class_has_its_own_share() {
        let mut s = Shares::default();
        let all = |s: &Shares| Class::ALL.map(|c| s.of(c));
        assert_eq!(all(&s), [12, 12, 12, 12, 12, 12, 12, 8, 4]);
        assert_eq!(s.total(), 96);
        for (class, weight) in Class::ALL.into_iter().zip(20..) {
            s.set(class, weight);
        }
        assert_eq!(all(&s), [20, 21, 22, 23, 24, 25, 26, 27, 28]);
    }

    #[test]
    fn costumes_are_rare_below_70() {
        let mut f = Finery::default();
        let levels = [1, 29, 30, 31, 43, 56, 68, 69, 70, 120];
        let chances = levels.map(|l| f.costume_chance(l));
        assert_eq!(chances, [3, 3, 5, 5, 10, 15, 19, 20, 80, 80]);
        assert!((1..120).all(|l| f.costume_chance(l) <= f.costume_chance(l + 1)));
        // a chance that falls is no trouble either
        (f.costumes_from, f.costumes_to) = (100, 0);
        assert_eq!([30, 69].map(|l| f.costume_chance(l)), [100, 0]);
        f.costumes = false;
        assert_eq!(levels.map(|l| f.costume_chance(l)), [0; 10]);
    }

    #[test]
    fn what_takes_the_place_of_what() {
        let target = ObjId(7);
        for a in [
            Action::Walk { x: 1.0, z: 2.0 },
            Action::Follow { target, range: 1.0 },
            Action::PickUp { item: target },
            Action::Attack { target },
            Action::Shoot { target },
            Action::WandAttack { target },
            Action::CastSkill { skill: 1, target },
            Action::SitDown,
            Action::StandUp,
            Action::Teleport(Place {
                world: WorldId(1),
                x: 1.0,
                z: 2.0,
            }),
        ] {
            assert!(a.is_exclusive(), "{a:?}");
        }
        let (storage_id, count) = (3, 1);
        for a in [
            Action::UseItem { storage_id },
            Action::Equip {
                storage_id,
                part: 10,
            },
            Action::TakeOff { storage_id },
            Action::Buy {
                npc: target,
                item: 5,
                count,
            },
            Action::Sell {
                npc: target,
                storage_id,
                count,
            },
            Action::SpendPoints(Stats::default()),
            Action::RaiseSkill { skill: 1, level: 2 },
            Action::ChangeJob { job: 1 },
            Action::Give { item: 5, count },
            Action::GiveFinished {
                item: 5,
                count,
                finish: Finish::default(),
                card: 0,
            },
            Action::Revive,
            Action::StopExp(true),
        ] {
            assert!(!a.is_exclusive(), "{a:?}");
        }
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
