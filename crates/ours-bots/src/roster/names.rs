//! Names and personalities, drawn from the bot's index (#162).
//!
//! Everything here is a pure function of the index: no clock, no random numbers. A character keeps the name it was
//! created with, so a change of the tables below only gives new bots other names. A personality is not stored: a change
//! of its shares changes existing bots.

use crate::types::{BotIndex, Personality};
use flyff_rules::appearance::CreationLimits;
use flyff_rules::names::{NameLimits, NameRules, validate_character_name};

/// How many names are drawn for one bot before it goes without. Most bots take their first.
const DRAWS: u32 = 200;

/// Separate draws for separate questions, so that a pro is not more often a girl than a noob is.
const SALT_NAME: u64 = 0x4E41_4D45;
const SALT_PERSON: u64 = 0x5045_5253;
const SALT_LOOKS: u64 = 0x4C4F_4F4B;

/// Words that no bot's name may contain, in lower case: slurs and the like that a stem and a tail could make together.
/// Our own list, because the server's (`InvalidName_ENG.inc`) lacks most of them. For players nothing changes.
const BLOCKED: &[&str] = &[
    "chink", "coon", "darkey", "darkie", "darky", "dyke", "fag", "gook", "gyppo", "hitler", "kike",
    "nazi", "negro", "nigg", "paki", "rape", "retard", "shit", "slut", "spic", "tranny", "whore",
];

/// Name stems in the style of the players of 2006. With [`TAILS`] some make a word that nobody should be called;
/// [`BLOCKED`] keeps those out. After a change here or there, read through the new combinations: the list only has the
/// words somebody thought of.
const STEMS: &[&str] = &[
    "Dark", "Shadow", "Blade", "Kira", "Luna", "Nyx", "Rin", "Zero", "Ryu", "Sora", "Kai", "Mira",
    "Aki", "Neko", "Yuki", "Hikari", "Ace", "Fury", "Storm", "Frost", "Blaze", "Raven", "Ash",
    "Ember", "Jade", "Sky", "Nova", "Vex", "Rogue", "Cloud", "Leon", "Aria", "Lilith", "Seraph",
    "Tenshi", "Kuro", "Shiro", "Akuma", "Zeph", "Drako", "Lyra", "Faye", "Mika", "Ren", "Toki",
    "Pixel", "Bunny", "Cookie", "Mochi", "Pudding", "Sugar", "Candy", "Muffin", "Pocky", "Kitty",
    "Panda",
];

/// Second parts; the empty ones make plain names more common.
const TAILS: &[&str] = &[
    "", "", "", "x", "z", "chan", "kun", "sama", "ie", "y", "ito", "ra", "blade", "fire", "wing",
    "heart", "star", "moon", "boi", "girl", "lord", "fang", "soul", "angel", "neko", "dragon",
    "knight", "mage",
];

/// Mixes a number's bits (SplitMix64), so that neighbouring indices have nothing in common.
fn mix(z: u64) -> u64 {
    let z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The bot's number for one question.
fn roll(index: BotIndex, salt: u64) -> u64 {
    mix(u64::from(index.0) ^ (salt << 32))
}

/// An entry of a table that is not empty.
fn pick(table: &[&'static str], r: u64) -> &'static str {
    let n = r % (table.len() as u64).max(1);
    usize::try_from(n)
        .ok()
        .and_then(|i| table.get(i))
        .copied()
        .unwrap_or("")
}

/// The name of draw number `draw`, whether the server allows it or not.
fn draw_name(index: BotIndex, draw: u32) -> String {
    let r = mix(roll(index, SALT_NAME).wrapping_add(u64::from(draw)));
    dress(pick(STEMS, r), pick(TAILS, r >> 16), r >> 32)
}

/// Stem and tail as one name, in one of the ways players write them.
fn dress(stem: &str, tail: &str, r: u64) -> String {
    let plain = format!("{stem}{tail}");
    match r % 6 {
        0 => format!("xX{plain}Xx"),
        1 | 2 => format!("{plain}{}", (r >> 8) % 100),
        3 => plain.to_lowercase(),
        _ => plain,
    }
}

/// The name has none of the [`BLOCKED`] words, however it is written.
fn decent(name: &str) -> bool {
    let name = name.to_lowercase();
    !BLOCKED.iter().any(|word| name.contains(word))
}

/// The names of a bot, the best first: those of its draws that the server's rules for players and our own
/// [`BLOCKED`] words allow. The next one is for when a name is taken.
pub fn names<'a>(
    index: BotIndex,
    rules: &'a NameRules,
    limits: NameLimits,
) -> impl Iterator<Item = String> + 'a {
    let (min, max) = (limits.min_name_letters, limits.max_name_letters);
    (0..DRAWS)
        .map(move |draw| draw_name(index, draw))
        .filter(|name| decent(name))
        .filter(move |name| validate_character_name(name, rules, min, max).is_ok())
}

/// How the bot plays: of ten bots about three are noobs, five casuals and two pros.
pub fn personality(index: BotIndex) -> Personality {
    match roll(index, SALT_PERSON) % 10 {
        0..=2 => Personality::Noob,
        3..=7 => Personality::Casual,
        _ => Personality::Pro,
    }
}

/// What a new character looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Looks {
    /// 0 male, 1 female.
    pub sex: u8,
    /// The hair mesh.
    pub hair: u8,
    /// The head mesh.
    pub head: u8,
}

/// The looks of a new bot, within what the data lets a player choose.
pub fn looks(index: BotIndex, limits: CreationLimits) -> Looks {
    let r = roll(index, SALT_LOOKS);
    let below = |r: u64, n: u32| u8::try_from(r % u64::from(n.max(1))).unwrap_or(0);
    Looks {
        sex: below(r, 2),
        hair: below(r >> 8, limits.hair),
        head: below(r >> 24, limits.head),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn first(index: u32, rules: &NameRules) -> String {
        names(BotIndex(index), rules, NameLimits::default())
            .next()
            .expect("a name")
    }

    /// Pinned, not compared with a second call: only so does a draw that changes from start to start, or an edit that
    /// moves everybody, show.
    #[test]
    fn the_index_decides_name_and_personality() {
        let rules = NameRules::default();
        let who: Vec<_> = (0..4)
            .map(|i| (first(i, &rules), personality(BotIndex(i))))
            .collect();
        let expected = [
            ("Kaigirl", Personality::Noob),
            ("Akumamoon", Personality::Casual),
            ("Seraphfang", Personality::Noob),
            ("Pocky23", Personality::Noob),
        ];
        assert_eq!(who, expected.map(|(name, p)| (name.to_owned(), p)));
    }

    #[test]
    fn refused_names_are_passed_over() {
        let free = NameRules::default();
        let name = first(0, &free);
        let banned = NameRules {
            invalid_substrings: vec![name.to_lowercase()],
            ..NameRules::default()
        };
        assert_ne!(first(0, &banned), name);
        // the limits are the server's settings, not ours
        let short = NameLimits {
            min_name_letters: 4,
            max_name_letters: 6,
        };
        for i in 0..200 {
            let n = names(BotIndex(i), &free, short).next().expect("a name");
            assert!((4..=6).contains(&n.len()), "{n}");
        }
    }

    /// Every stem with every tail, in every way a draw writes them. The three words are spelled out, so that a block
    /// list that loses one, or a table that makes a new one, shows here.
    #[test]
    fn no_stem_and_tail_make_a_slur() {
        let mut refused = std::collections::BTreeSet::new();
        for stem in STEMS {
            for tail in TAILS {
                let ways = (0..6).map(|way| dress(stem, tail, way));
                let passed = ways.filter(|name| decent(name)).count();
                assert!(passed == 0 || passed == 6, "{stem}{tail}: {passed} of 6");
                if passed == 0 {
                    refused.insert(format!("{stem}{tail}"));
                }
            }
        }
        assert_eq!(
            refused.into_iter().collect::<Vec<_>>(),
            ["Ashito", "Darkie", "Darky"]
        );
        // and the bots' names go through it: bot 31 drew one of them first
        for i in 0..3000 {
            let rules = NameRules::default();
            for name in names(BotIndex(i), &rules, NameLimits::default()).take(5) {
                let lower = name.to_lowercase();
                for word in ["darkie", "darky", "ashito"] {
                    assert!(!lower.contains(word), "bot {i}: {name}");
                }
            }
        }
    }

    #[test]
    fn a_bot_has_many_names_to_fall_back_on() {
        for i in 0..200 {
            let all: HashSet<String> =
                names(BotIndex(i), &NameRules::default(), NameLimits::default())
                    .map(|n| n.to_lowercase())
                    .collect();
            assert!(all.len() > 100, "bot {i}: {} names", all.len());
        }
    }

    #[test]
    fn personalities_and_sexes_are_mixed() {
        let mut kinds = [0u32; 3];
        let mut girls = [0u32; 3];
        for i in (0..3000).map(BotIndex) {
            let k = personality(i) as usize;
            kinds[k] += 1;
            girls[k] += u32::from(looks(i, CreationLimits::default()).sex);
        }
        // 30, 50 and 20 percent, and half of each are girls
        for (k, share) in [900, 1500, 600].into_iter().enumerate() {
            assert!(kinds[k].abs_diff(share) < 120, "{kinds:?}");
            assert!(girls[k].abs_diff(share / 2) < 90, "{girls:?} of {kinds:?}");
        }
    }

    #[test]
    fn looks_stay_within_what_the_data_allows() {
        let limits = CreationLimits { hair: 5, head: 3 };
        let all: Vec<Looks> = (0..300).map(|i| looks(BotIndex(i), limits)).collect();
        let hairs: HashSet<u8> = all.iter().map(|l| l.hair).collect();
        let heads: HashSet<u8> = all.iter().map(|l| l.head).collect();
        assert_eq!(hairs, (0..5).collect());
        assert_eq!(heads, (0..3).collect());
    }
}
