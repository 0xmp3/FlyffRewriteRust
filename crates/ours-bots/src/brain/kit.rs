//! What a finished set is: every piece a bot of some class and level has on when nothing is missing, with its upgrade, element
//! and cards (#214).
//!
//! No behaviour, and nothing is remembered: the same bot at the same level always has the same set. Two ask for it: whoever
//! sees to the gear of a bot that is playing, and the start of a new bot. So the two agree, and nothing is given twice.
//!
//! **Which items** is read from the loaded data, by rules and without a list. Gear: what the bot can wear at its level and the server can
//! upgrade, with the highest attack or defence. That goes on above the last level of the shops, to what only monsters drop. Not taken: what has no
//! price (gifts of events, and weapons for tests), what was made to be paid for or to end, and ultimate weapons. Jewels: those
//! that give the most of what the class wants.
//!
//! **How far it is upgraded** hangs on the bot's level and its [`luck`]. More luck is never worse, and no level is worse than the one
//! before it. The shares are decisions of this project.

use super::gear::score;
use crate::roster::classes::{
    Ask, Beside, SECOND_JOB_LEVEL, build, first_job, luck, second_arms, second_job,
};
use crate::types::{Action, BagItem, BotIndex, Class, Finery, Finish};
use crate::world::shops::price;
use flyff_common::defs::attribute::{
    DST_ADJDEF, DST_ATKPOWER_RATE, DST_CHR_DMG, DST_DEX, DST_HP_MAX, DST_HP_MAX_RATE, DST_INT,
    DST_STA, DST_STR, HD_ONE, HD_TWO,
};
use flyff_common::defs::itemkind::{
    IK3_ARROW, IK3_BOOTS, IK3_BOW, IK3_EARRING, IK3_GAUNTLET, IK3_HELMET, IK3_NECKLACE, IK3_RING,
    IK3_SHIELD, IK3_SOCKETCARD, IK3_SOCKETCARD2, IK3_SUIT,
};
use flyff_common::defs::job::{JOB_VAGRANT, MAX_LEVEL};
use flyff_common::defs::neuz::{
    PARTS_BULLET, PARTS_EARRING1, PARTS_EARRING2, PARTS_LWEAPON, PARTS_NECKLACE1, PARTS_RING1,
    PARTS_RING2,
};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_rules::consts::NULL_ID;
use flyff_rules::item::refine::MAX_ACCESSORY_AO;
use flyff_rules::item::smelt::{is_dice_refinery_able, is_ele_refinery_able, is_ultimate_weapon};

/// Bots of this level and above wear a set.
pub const SET_LEVEL: u32 = 70;
const _: () = assert!(SET_LEVEL >= SECOND_JOB_LEVEL);
/// From here on the suit has its fourth card, and the elements are higher.
const HIGH_LEVEL: u32 = 100;
/// The most arrows at once, as at the start of a bot.
const ARROWS: u32 = 1000;
/// The cards a suit has room for, and those of a weapon or a shield (the server's grant takes no more).
const SUIT_CARDS: u8 = 4;
const ARMS_CARDS: u8 = 10;
/// As high as weapons and armour go, and elements.
const TOP: u8 = 10;
const TOP_ELEMENT: u8 = 20;

/// One piece of a set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// What (`ItemProp` id).
    pub item: u32,
    /// How many, at most a stack.
    pub count: u32,
    /// Its upgrade, element and cards.
    pub finish: Finish,
    /// The card in each of its sockets; 0 without cards.
    pub card: u32,
    /// The part it goes on (`PARTS_*`); `None`: it stays in the bag (a Billposter's stick).
    ///
    /// Of two equal pieces (rings, earrings, a Blade's weapons) each has its own part. In the order of [`kit`] the server puts them
    /// there by itself when both parts are free (`body::act::goes_to`).
    pub part: Option<u32>,
}

impl Piece {
    /// What the bot asks for to get it.
    pub fn gift(&self) -> Action {
        Action::GiveFinished {
            item: self.item,
            count: self.count,
            finish: self.finish,
            card: self.card,
        }
    }

    /// `b` is such a piece, wherever it is. (Which card is in it, no view tells.)
    pub fn is(&self, b: &BagItem) -> bool {
        b.item == self.item && b.finish == self.finish
    }
}

/// The finished set of bot `index`, of `class` and `sex` (0 male, 1 female), at `level`, in the order to put it on. It is made for
/// the job of [`grown_job`](crate::roster::classes::grown_job) and the weapons of [`second_arms`]. `finery`: whether sets are
/// upgraded, and how many bots are maxed.
///
/// Everything the bot fights with has to be in it, arrows and the spare weapon too: in a new bot's start it takes the place of all
/// other gear ([`Start::finished`](crate::roster::levels::Start::finished)).
///
/// Empty: there is no such set (below [`SET_LEVEL`]), and the bot goes on with what the shops sell.
pub fn kit(
    data: &GameData,
    index: BotIndex,
    class: Class,
    sex: u8,
    level: u32,
    finery: &Finery,
) -> Vec<Piece> {
    if level < SET_LEVEL {
        return Vec::new();
    }
    let pick = Pick {
        data,
        class,
        sex,
        level,
    };
    let work = Work::of(index, level, finery);
    let arms = second_arms(class, index);
    let hands = if arms.two_handed { HD_TWO } else { HD_ONE };
    let gear = |p: &ItemProp, part| Piece {
        item: p.id,
        count: 1,
        finish: work.finish(p),
        card: pick.card(p, &work),
        part,
    };
    let worn = |p: &ItemProp| gear(p, Some(p.parts));
    let mut set = Vec::new();
    // the weapon first: arrows need the bow in hand
    if let Some(p) = pick.gear(arms.main, Some(hands)) {
        set.push(worn(p));
        if arms.beside == Beside::Weapon {
            set.push(gear(p, Some(PARTS_LWEAPON)));
        }
    }
    if arms.beside == Beside::Shield {
        set.extend(pick.gear(IK3_SHIELD, None).map(worn));
    }
    if arms.main == IK3_BOW {
        set.extend(pick.arrows().map(|p| Piece {
            item: p.id,
            count: p.pack_max.clamp(1, ARROWS),
            finish: Finish::default(),
            card: 0,
            part: Some(PARTS_BULLET),
        }));
    }
    for kind in [IK3_SUIT, IK3_HELMET, IK3_GAUNTLET, IK3_BOOTS] {
        set.extend(pick.gear(kind, None).map(worn));
    }
    let jewels: [(u32, u32, &[u32]); 3] = [
        (IK3_RING, main_stat(class), &[PARTS_RING1, PARTS_RING2]),
        (
            IK3_EARRING,
            if hits(class) { DST_CHR_DMG } else { DST_ADJDEF },
            &[PARTS_EARRING1, PARTS_EARRING2],
        ),
        (IK3_NECKLACE, DST_HP_MAX, &[PARTS_NECKLACE1]),
    ];
    for (kind, dst, parts) in jewels {
        let (jewel, upgrade) = if work.maxed {
            (pick.best_jewel(kind, dst), MAX_JEWEL)
        } else {
            (pick.jewel(kind, dst), 0)
        };
        set.extend(jewel.into_iter().flat_map(|item| {
            parts.iter().map(move |part| Piece {
                item,
                count: 1,
                finish: Finish::plus(upgrade),
                card: 0,
                part: Some(*part),
            })
        }));
    }
    let spare = arms.spare.and_then(|kind| pick.gear(kind, None));
    set.extend(spare.map(|p| gear(p, None)));
    set
}

/// As high as jewels go that can be upgraded.
const MAX_JEWEL: u8 = MAX_ACCESSORY_AO as u8;

/// The stat a class puts the most points into (`DST_*`); of equal ones the first.
fn main_stat(class: Class) -> u32 {
    let stats = build(class)
        .into_iter()
        .zip([DST_STR, DST_STA, DST_DEX, DST_INT]);
    let best = stats.reduce(|a, b| if b.0 > a.0 { b } else { a });
    best.map_or(DST_STR, |(_, dst)| dst)
}

/// Its earrings and cards are for damage. The Knight, who stands in front, and those with little HP have them for defence and HP.
fn hits(class: Class) -> bool {
    matches!(
        class,
        Class::Blade | Class::Jester | Class::Ranger | Class::Billposter
    )
}

/// How far a bot's set is upgraded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Work {
    /// Weapons and armour, `+N`.
    upgrade: u8,
    /// The element, always the same one for a bot, and its level.
    element: (u8, u8),
    /// How many cards the suit has.
    suit_cards: u8,
    /// Everything is as high as it goes.
    maxed: bool,
}

impl Work {
    fn of(index: BotIndex, level: u32, finery: &Finery) -> Self {
        if !finery.upgrades {
            return Self {
                upgrade: 0,
                element: (0, 0),
                suit_cards: 0,
                maxed: false,
            };
        }
        // (1 to 5, `SAI79`)
        let element = 1 + (index.0 % 5) as u8;
        if level >= MAX_LEVEL && luck(index, Ask::Maxed) < finery.maxed {
            return Self {
                upgrade: TOP,
                element: (element, TOP_ELEMENT),
                suit_cards: SUIT_CARDS,
                maxed: true,
            };
        }
        let luck = luck(index, Ask::Upgrade);
        // the least at this level, and one more from each of these numbers on
        let (least, more): (u8, &[u32]) = match level {
            ..80 => (6, &[50, 70, 85]),
            80..105 => (7, &[40, 75]),
            105..MAX_LEVEL => (8, &[40, 75]),
            _ => (9, &[50]),
        };
        // 4 to 6, and 6 to 10 (the luck is below 100)
        let (element_level, suit_cards) = if level < HIGH_LEVEL {
            (4 + luck * 3 / 100, SUIT_CARDS - 1)
        } else {
            (6 + luck * 5 / 100, SUIT_CARDS)
        };
        Self {
            upgrade: least + more.iter().filter(|from| luck >= **from).count() as u8,
            element: (element, element_level as u8),
            suit_cards,
            maxed: false,
        }
    }

    /// How many cards are in `p`. Weapons and shields have them only when all is maxed.
    fn cards(&self, p: &ItemProp) -> u8 {
        match p.item_kind3 {
            IK3_SUIT => self.suit_cards,
            IK3_HELMET | IK3_GAUNTLET | IK3_BOOTS => 0,
            _ if self.maxed => ARMS_CARDS,
            _ => 0,
        }
    }

    /// The finish of the weapon or armour `p`. Of the armour only the suit takes an element.
    fn finish(&self, p: &ItemProp) -> Finish {
        let plain = Finish::plus(self.upgrade).with_cards(self.cards(p));
        let (element, level) = self.element;
        if is_ele_refinery_able(p) {
            plain.with_element(element, level)
        } else {
            plain
        }
    }
}

/// Picks the items for a bot.
struct Pick<'a> {
    data: &'a GameData,
    class: Class,
    sex: u8,
    level: u32,
}

impl<'a> Pick<'a> {
    /// All of `kind` (`IK3_*`) that it can wear, and that are there for everybody and for good.
    fn all(&self, kind: u32) -> impl Iterator<Item = &'a ItemProp> + use<'a> {
        let (data, class, sex, level) = (self.data, self.class, self.sex, self.level);
        let ids = data.item_index.by_kind3.get(kind as usize);
        let all = ids.into_iter().flatten().filter_map(|i| data.item(*i));
        all.filter(move |p| {
            let jobs = [NULL_ID, JOB_VAGRANT, first_job(class), second_job(class)];
            jobs.contains(&p.item_job)
                && (p.item_sex == NULL_ID || p.item_sex == u32::from(sex))
                // (an item without a level has the highest number there)
                && p.limit_level1 <= level
                && price(p).is_some()
                && p.charged <= 0
                && p.circle_time == NULL_ID
        })
    }

    /// The best weapon or armour of `kind`, held with `hands` (`HD_*`). What is made for its second job goes before the rest, also where
    /// that is a little better: so all four parts of the armour are of one set. (No weapons or shields are for both, so there it changes nothing.)
    fn gear(&self, kind: u32, hands: Option<u32>) -> Option<&'a ItemProp> {
        let own = second_job(self.class);
        self.all(kind)
            .filter(|p| is_dice_refinery_able(p) && !is_ultimate_weapon(p))
            .filter(|p| hands.is_none_or(|h| p.handed == h))
            .max_by_key(|p| {
                let common = std::cmp::Reverse(p.id);
                (p.item_job == own, score(p), p.limit_level1, common)
            })
    }

    fn arrows(&self) -> Option<&'a ItemProp> {
        self.all(IK3_ARROW)
            .max_by_key(|p| (p.limit_level1, std::cmp::Reverse(p.id)))
    }

    /// The jewel of `kind` that gives the most of `dst` as it is.
    fn jewel(&self, kind: u32, dst: u32) -> Option<u32> {
        let gives = |p: &ItemProp| {
            let all = p.dest_param.iter().zip(p.adj_param_val);
            let same = all.filter(|(d, _)| **d == dst).map(|(_, n)| n);
            same.max().filter(|n| *n > 0)
        };
        let all = self.all(kind).filter_map(|p| Some((gives(p)?, p)));
        all.max_by_key(|(n, p)| (*n, std::cmp::Reverse(p.id)))
            .map(|(_, p)| p.id)
    }

    /// The jewel of `kind` that gives the most of `dst` once it is upgraded as far as it goes; of equal ones that which gives
    /// something else too.
    fn best_jewel(&self, kind: u32, dst: u32) -> Option<u32> {
        let all = self.all(kind).filter_map(|p| {
            let gives = self.data.accessory.bonus(p.id, usize::from(MAX_JEWEL))?;
            let same = gives.iter().find(|[d, _]| u32::try_from(*d) == Ok(dst))?;
            Some((same[1], gives.len(), std::cmp::Reverse(p.id)))
        });
        all.max().map(|(.., id)| id.0)
    }

    /// The card in the sockets of `p`; 0 when `work` puts none in.
    fn card(&self, p: &ItemProp, work: &Work) -> u32 {
        if work.cards(p) == 0 {
            return 0;
        }
        let (kind, dst) = match p.item_kind3 {
            IK3_SUIT if hits(self.class) => (IK3_SOCKETCARD, DST_ATKPOWER_RATE),
            IK3_SUIT => (IK3_SOCKETCARD, DST_HP_MAX_RATE),
            _ => (IK3_SOCKETCARD2, main_stat(self.class)),
        };
        // what each one gives, the best first
        let cards = self.all(kind).filter_map(|c| {
            let of = self
                .data
                .item_etc
                .piercing
                .iter()
                .find(|d| d.item == c.id)?;
            let mut same = of
                .params
                .iter()
                .filter(|[d, _]| u32::try_from(*d) == Ok(dst));
            Some((std::cmp::Reverse(same.next()?[1]), c.id))
        });
        let mut cards: Vec<_> = cards.collect();
        cards.sort_unstable();
        cards.dedup_by_key(|(gives, _)| *gives);
        // below the high levels the second best
        let nth = usize::from(self.level < HIGH_LEVEL);
        let card = cards.get(nth).or(cards.last());
        card.map_or(0, |(_, id)| *id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_known_again_by_its_finish() {
        let finish = Finish::plus(7);
        let piece = Piece {
            item: 5,
            count: 1,
            finish,
            card: 0,
            part: None,
        };
        let has = |item, finish| BagItem {
            storage_id: 1,
            item,
            count: 1,
            worn: true,
            part: Some(10),
            finish,
        };
        assert!(piece.is(&has(5, finish)));
        assert!(!piece.is(&has(6, finish)));
        assert!(!piece.is(&has(5, Finish::default())), "not upgraded");
        let gift = Action::GiveFinished {
            item: 5,
            count: 1,
            finish,
            card: 0,
        };
        assert_eq!(piece.gift(), gift);
    }
}
