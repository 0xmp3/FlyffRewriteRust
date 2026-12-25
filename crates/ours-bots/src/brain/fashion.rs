//! Behaviour: wear a costume over the armour (#214). All of it is a gift of the server, for good, and shows who a bot is: it changes
//! no number.
//!
//! **Who** ([`is_dressed`]): the settings say how many of a hundred bots of a level (`Finery::costume_chance`). Pros more often than noobs,
//! with the same number in all ([`chance`]). As that never falls with the level, no bot loses its costume by growing.
//!
//! **Which** ([`look`]) hangs on the bot's number alone, and is read from the loaded data by rules, without a list. Two of three wear a
//! full set of hat, suit, gloves and shoes: four pieces whose icons have the same name but for the part. The others mix: a suit, and
//! each of the other pieces from anywhere or not at all. Not taken: what gives a bonus, what was not made to be paid for, and
//! what is bound from the start (gifts of events). The sets for Christmas are for half of the dressed, in December only (UTC).
//!
//! **Getting it on:** one piece at a time, as with the finished set ([`super::gear`]). What counts is read from the bag before every asking, so
//! a new login goes on where the last one ended. From asking until the piece is on, the bot does not go to town; on a trip it asks for
//! none. A piece that does not come or does not go on is tried [`TRIES`] times, with a pause, and then not again at this login.
//! Without room nothing is tried: the bot is free to go to town and sell.
//!
//! **What changes later.** Nothing is ever taken off without something else for the same part. When the settings say that a bot has no costume, it is
//! left as it is: what it wears stays on, a set for Christmas too, and it gets nothing new. When its look changes, for Christmas and back, the old
//! piece stays in the bag (what was paid for is never sold) and is put on again from there. So these are four slots at most.

use super::gear::{RESERVE, Who};
use super::{Behaviour, Dice, Mind, SECOND};
use crate::roster::classes::{Ask, luck};
use crate::roster::names::personality;
use crate::types::{Action, Actions, BotIndex, Finery, Finish, Personality, View};
use flyff_common::defs::neuz::{PARTS_BOOTS, PARTS_CLOTH, PARTS_GLOVE, PARTS_HAT};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_rules::consts::NULL_ID;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// The parts of a costume, the suit first: whoever wears anything wears that.
const PARTS: [u32; 4] = [PARTS_CLOTH, PARTS_HAT, PARTS_GLOVE, PARTS_BOOTS];
/// What a costume's icon calls these parts. (The longer word before the shorter one in it.)
const WORDS: [&str; 12] = [
    "suite", "suit", "upper", "hat", "cap", "mask", "gloves", "glove", "hand", "shoes", "boots",
    "foot",
];
/// The sets for Christmas, by the names of their icons.
const CHRISTMAS: [&str; 2] = ["santa", "rudolf"];

/// From having a piece to putting it on, at least and at most.
const CLICK: (u64, u64) = (SECOND, 4 * SECOND);
/// The pause after a piece that was not put on, and after one that did not come.
const AGAIN: u64 = 5 * SECOND;
const NO_GIFT: u64 = 300 * SECOND;
/// So often a piece is tried in all.
pub const TRIES: u32 = 3;

/// How many of a hundred bots of this personality wear a costume when it is `average` of all: at 80 it is 95 of the pros, 80 of the
/// casuals and 70 of the noobs. Two pros for three noobs (`roster::names::personality`) keep the average.
pub fn chance(average: u32, p: Personality) -> u32 {
    let average = average.min(100);
    // nothing at 0 and at 100, and rising with the average everywhere
    let more = |most: u32| (most * average * (100 - average) + 800) / 1600;
    match p {
        Personality::Pro => average + more(15),
        Personality::Casual => average,
        Personality::Noob => average - more(10),
    }
}

/// Bot `index` has a costume at `level`.
pub fn is_dressed(index: BotIndex, level: u32, finery: &Finery) -> bool {
    let average = finery.costume_chance(level);
    luck(index, Ask::Costume) < chance(average, personality(index))
}

/// The costumes for one sex.
#[derive(Debug, Default)]
pub struct Wardrobe {
    /// The full sets, in the order of [`PARTS`]; those for Christmas apart.
    pub sets: Vec<[u32; 4]>,
    /// See there.
    pub christmas: Vec<[u32; 4]>,
    /// All single pieces for each of the parts, without those for Christmas.
    pub pieces: [Vec<u32>; 4],
}

impl Wardrobe {
    /// Those of the loaded data for `sex` (0 male, 1 female).
    pub fn of(data: &GameData, sex: u8) -> Self {
        let mut all: Vec<&ItemProp> = data.items.values().collect();
        all.sort_by_key(|p| p.id);
        let mut own = Self::default();
        let mut sets = BTreeMap::<String, [Option<u32>; 4]>::new();
        for p in all {
            let plain = p.dest_param.iter().all(|dst| *dst == NULL_ID);
            let fits = p.item_sex == u32::from(sex) && p.item_job == NULL_ID;
            if !(plain && fits && p.charged > 0 && p.flag == 0 && p.limit_level1 == NULL_ID) {
                continue;
            }
            let Some(at) = PARTS.iter().position(|part| *part == p.parts) else {
                continue;
            };
            let name = set_name(&p.icon);
            if !is_christmas(&name)
                && let Some(pieces) = own.pieces.get_mut(at)
            {
                pieces.push(p.id);
            }
            // (some sets are there twice, and some pieces have the icon of another: the first ones belong together)
            if let Some(piece) = sets.entry(name).or_default().get_mut(at) {
                piece.get_or_insert(p.id);
            }
        }
        for (name, set) in sets {
            if let [Some(a), Some(b), Some(c), Some(d)] = set {
                let list = if is_christmas(&name) {
                    &mut own.christmas
                } else {
                    &mut own.sets
                };
                list.push([a, b, c, d]);
            }
        }
        own
    }
}

/// An icon's name without its part.
fn set_name(icon: &str) -> String {
    let icon = icon.to_lowercase();
    let name = icon.trim_end_matches(".dds").to_owned();
    let name = WORDS.iter().fold(name, |name, word| name.replace(word, ""));
    // (one glove is called `hand_`)
    name.trim_end_matches('_').to_owned()
}

fn is_christmas(name: &str) -> bool {
    CHRISTMAS.iter().any(|word| name.contains(word))
}

/// What bot `index` wears, if it is dressed at all, always the same: the pieces (`ItemProp` ids) with their parts. `december`: it is.
pub fn look(own: &Wardrobe, index: BotIndex, december: bool) -> Vec<(u32, u32)> {
    let mut dice = Dice(u64::from(index.0) << 32 | 0x4452_4553);
    // (every number is drawn, needed or not: so December changes nothing for the others)
    let [christmas, full, which] = [(); 3].map(|()| dice.next());
    if full % 3 < 2 {
        // three of four of these: half of all. (Those who mix would keep the Santa hat on when they have no other)
        let festive = pick(&own.christmas, which).filter(|_| december && christmas % 4 < 3);
        let Some(set) = festive.or_else(|| pick(&own.sets, which)) else {
            return Vec::new();
        };
        return set.into_iter().zip(PARTS).collect();
    }
    let mixed = own.pieces.iter().zip(PARTS).filter_map(|(all, part)| {
        let (wanted, which) = (dice.next(), dice.next());
        let bare = part != PARTS_CLOTH && wanted % 3 == 0;
        pick(all, which).filter(|_| !bare).map(|item| (item, part))
    });
    mixed.collect()
}

fn pick<T: Copy>(all: &[T], number: u64) -> Option<T> {
    let at = number % (all.len() as u64).max(1);
    all.get(usize::try_from(at).ok()?).copied()
}

/// The day `days` after 1970-01-01 is in December.
pub fn is_december(days: u64) -> bool {
    // years that begin in March (Howard Hinnant's `civil_from_days`): December is the tenth month, from day 275 on
    let day = (days + 719_468) % 146_097;
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    (275..306).contains(&of_year)
}

/// The days since 1970-01-01 (UTC).
fn today() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |t| t.as_secs() / 86_400)
}

/// See the module.
pub struct Fashion {
    /// Tells the day, as [`today`] does.
    today: fn() -> u64,
    /// Its look, and whether it is that of December.
    look: Option<(bool, Vec<(u32, u32)>)>,
    /// The stack it is about to put on, and when.
    next: Option<(u32, u64)>,
    /// What it asked for last, and which piece that is about.
    asked: Option<(Action, u32)>,
    /// Pieces that did not come or were not put on, how often, and not again before this tick.
    failed: Vec<(u32, u32, u64)>,
}

impl Default for Fashion {
    fn default() -> Self {
        Self {
            today,
            look: None,
            next: None,
            asked: None,
            failed: Vec::new(),
        }
    }
}

impl Fashion {
    /// What came of the last asking. Told by the bag, as in [`super::gear`].
    fn hear(&mut self, view: &View, who: &Who<'_>) {
        let Some((action, item)) = self.asked.take() else {
            return;
        };
        let mut bag = view.me.bag.iter();
        let (came, needs_room, pause) = match action {
            Action::Equip { storage_id, part } => (
                bag.clone().any(|b| b.storage_id == storage_id && b.worn),
                bag.any(|b| b.part == Some(part)),
                AGAIN,
            ),
            _ => (bag.any(|b| b.item == item), true, NO_GIFT),
        };
        let known = self.failed.iter().position(|(f, ..)| *f == item);
        let tries = known.map_or(0, |i| self.failed.swap_remove(i).1);
        // (for want of room is no failed try; onto an empty part a piece needs none)
        if !came && !(needs_room && who.free_slots() == 0) {
            tracing::debug!(target: "ours::bots", bot = who.index.0, item, ?action, "no costume");
            self.failed.push((item, tries + 1, view.tick + pause));
        }
    }

    /// One tick of a bot that has a costume ([`is_dressed`]). `None`: nothing to do now. `away`: it is on a trip to town.
    /// `december`: it is. `click`: how long it takes to put something on.
    pub fn dress(
        &mut self,
        view: &View,
        who: &Who<'_>,
        away: bool,
        december: bool,
        click: impl FnOnce((u64, u64)) -> u64,
    ) -> Option<Actions> {
        if away {
            return None;
        }
        let now = view.tick;
        let holds = Some(Actions::none());
        if self.asked.is_some_and(|(a, _)| view.pending.contains(&a)) {
            return holds;
        }
        self.hear(view, who);
        if self.look.as_ref().is_none_or(|(of, _)| *of != december) {
            let own = Wardrobe::of(who.data, who.sex);
            self.look = Some((december, look(&own, who.index, december)));
        }
        let look = self.look.as_ref().map_or(&[][..], |(_, look)| look);
        let bag = &view.me.bag;
        let on = |part| bag.iter().find(|b| b.part == Some(part));
        let mut open = look.iter().copied().filter(|(item, part)| {
            let waits = |(f, tries, until): &(u32, u32, u64)| {
                f == item && (*tries >= TRIES || now < *until)
            };
            on(*part).is_none_or(|b| b.item != *item) && !self.failed.iter().any(waits)
        });
        // what it has goes on before it asks for more
        let has = |item| bag.iter().find(|b| b.item == item && !b.worn);
        let has_room = |part| on(part).is_none() || who.free_slots() > 0;
        let ready = open
            .clone()
            .filter(|(_, part)| has_room(*part))
            .find_map(|(item, part)| Some((has(item)?, part)));
        if let Some((b, part)) = ready {
            let storage_id = b.storage_id;
            let at = match self.next {
                Some((stack, at)) if stack == storage_id => at,
                _ => now + click(CLICK),
            };
            self.next = Some((storage_id, at));
            if now < at {
                return holds;
            }
            self.next = None;
            let action = Action::Equip { storage_id, part };
            self.asked = Some((action, b.item));
            return Some(Actions::one(action));
        }
        let (item, _) = open.next().filter(|_| who.free_slots() > RESERVE)?;
        let action = Action::GiveFinished {
            item,
            count: 1,
            finish: Finish::default(),
            card: 0,
        };
        self.asked = Some((action, item));
        tracing::debug!(target: "ours::bots", bot = who.index.0, item, "given a costume");
        Some(Actions::one(action))
    }
}

impl Behaviour for Fashion {
    fn name(&self) -> &'static str {
        "fashion"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        if !is_dressed(mind.index, view.me.level, &mind.shared.finery()) {
            return None;
        }
        let shared = std::sync::Arc::clone(&mind.shared);
        let who = Who::of(&shared, mind, view);
        let (away, dice) = (mind.trip.is_some(), &mut mind.dice);
        let december = is_december((self.today)());
        self.dress(view, &who, away, december, |c| dice.ticks(c))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{hunter, view};
    use super::*;
    use crate::brain::Shared;
    use crate::world::grounds::Grounds;
    use crate::world::path::Maps;
    use std::sync::Arc;

    const ALL: [Personality; 3] = [Personality::Noob, Personality::Casual, Personality::Pro];

    #[test]
    fn pros_are_dressed_more_often_and_the_average_stays() {
        let of = |average| ALL.map(|p| chance(average, p));
        assert_eq!(of(80), [70, 80, 95]);
        assert_eq!(of(3), [1, 3, 6]);
        assert_eq!([0, 100, 200].map(of), [[0; 3], [100; 3], [100; 3]]);
        for n in 0..100 {
            // nobody loses anything when the chance rises
            assert!(of(n).iter().zip(of(n + 1)).all(|(a, b)| *a <= b), "{n}");
            let [noob, casual, pro] = of(n);
            assert!(noob <= casual && casual <= pro, "{n}");
            let sum = 3 * noob + 5 * casual + 2 * pro;
            assert!(sum.abs_diff(10 * n) <= 3, "{n}: {sum}");
        }
    }

    #[test]
    fn as_many_are_dressed_as_the_settings_say() {
        const BOTS: u32 = 20_000;
        let finery = Finery::default();
        let dressed = |level: u32, f: &Finery| {
            (0..BOTS)
                .map(BotIndex)
                .filter(|i| is_dressed(*i, level, f))
                .collect::<Vec<_>>()
        };
        let mut before = Vec::new();
        for level in [1, 29, 30, 50, 69, 70, 120] {
            let now = dressed(level, &finery);
            let per_mille = now.len() as u32 * 1000 / BOTS;
            let wanted = finery.costume_chance(level) * 10;
            assert!(per_mille.abs_diff(wanted) <= 12, "{level}: {per_mille}");
            assert!(before.iter().all(|i| now.contains(i)), "lost at {level}");
            before = now;
        }
        // among the pros more than among the noobs
        let share = |p| {
            let own = |i: &BotIndex| personality(*i) == p;
            let all = (0..BOTS).map(BotIndex).filter(own).count();
            before.iter().filter(|i| own(i)).count() * 100 / all
        };
        let shares = ALL.map(share);
        for (has, wanted) in shares.into_iter().zip([70, 80, 95]) {
            assert!(has.abs_diff(wanted) <= 2, "{shares:?}");
        }
        let off = Finery {
            costumes: false,
            ..finery
        };
        assert_eq!(dressed(120, &off), []);
    }

    #[test]
    fn an_icon_tells_the_set() {
        let same = [
            ["itm_mCloIshoSuite.DDS", "itm_mCloIshoBoots.DDS"],
            ["itm_mCloSpyHat.dds", "Itm_mCloSpyGloves.dds"],
            ["itm_mCloA01Hand_.dds", "itm_mCloA01Upper.dds"],
            ["itm_mCloArt01Foot_32.dds", "itm_mCloArt01Cap_32.dds"],
        ];
        for [a, b] in same {
            assert_eq!(set_name(a), set_name(b));
        }
        assert_ne!(
            set_name("itm_mCloA01Cap.dds"),
            set_name("itm_mCloA02Cap.dds")
        );
        assert!(is_christmas(&set_name("Itm_fCloRudolf01Hat.dds")));
    }

    #[test]
    fn december_is_known_by_the_day() {
        // 30 November and 1 and 31 December 2026, 1 January 2027
        let days = [20_787, 20_788, 20_818, 20_819];
        assert_eq!(days.map(is_december), [false, true, true, false]);
        // 1 December 2028, after a leap day, and 31 days of it in every year
        assert_eq!([21_518, 21_519].map(is_december), [false, true]);
        let all = (0..146_097).filter(|d| is_december(*d)).count();
        assert_eq!(all, 400 * 31);
    }

    /// A set for all year (1 to 4) and one for Christmas (11 to 14), for men.
    fn costumes() -> Arc<Shared> {
        let mut data = GameData::default();
        let words = ["Suit", "Hat", "Gloves", "Shoes"];
        for (first, name) in [(1, "Spy"), (11, "Santa")] {
            for ((id, word), parts) in (first..).zip(words).zip(PARTS) {
                let item = ItemProp {
                    id,
                    parts,
                    icon: format!("itm_mClo{name}{word}.dds"),
                    item_sex: 0,
                    item_job: NULL_ID,
                    charged: 1,
                    dest_param: [NULL_ID; 3],
                    limit_level1: NULL_ID,
                    ..Default::default()
                };
                let _ = data.items.insert(id, item);
            }
        }
        let (maps, grounds) = (Maps::default(), Grounds::default());
        Arc::new(Shared::new(Arc::new(data), maps, grounds))
    }

    /// The first piece that bot `i` of level 80 asks for on that day, on a trip or not.
    fn asks_for(shared: &Arc<Shared>, i: u32, today: fn() -> u64, trip: bool) -> Option<u32> {
        let mut bot = hunter(shared, i);
        bot.mind.trip = trip.then_some(1000);
        let mut fashion = Fashion {
            today,
            ..Fashion::default()
        };
        let mut view = view(0, &[]);
        view.me.level = 80;
        let actions = fashion.step(&view, &mut bot.mind)?;
        match actions.as_slice() {
            [Action::GiveFinished { item, .. }] => Some(*item),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn it_goes_by_the_day_and_asks_for_nothing_on_a_trip() {
        let shared = costumes();
        let own = Wardrobe::of(&shared.data, 0);
        let festive = |i: &u32| {
            let i = BotIndex(*i);
            is_dressed(i, 80, &Finery::default()) && look(&own, i, true)[0].0 == 11
        };
        let i = (0..).find(festive).expect("one for Christmas");
        // 25 December 2026, and a month later
        assert_eq!(asks_for(&shared, i, || 20_812, false), Some(11));
        assert_eq!(asks_for(&shared, i, || 20_843, false), Some(1));
        assert_eq!(asks_for(&shared, i, || 20_812, true), None);
        // outside of tests it is the real day (midnight may pass in between)
        let now = || {
            let since = SystemTime::now().duration_since(UNIX_EPOCH);
            since.expect("after 1970").as_secs() / 86_400
        };
        let (before, day, after) = (now(), (Fashion::default().today)(), now());
        assert!(day == before || day == after, "{day}");
    }
}
