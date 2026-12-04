//! Generated names and personalities. Both follow from the bot's index alone, so a bot is the same person after every restart without a
//! table of its own: the name only matters at the first creation (the character keeps it), the personality is derived again each start.

/// A small seeded mix (SplitMix64).
pub fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn pick<'a>(list: &[&'a str], r: u64) -> &'a str {
    // BOUNDS: the lists are not empty and the remainder is below their length
    list.get((r % list.len() as u64) as usize)
        .copied()
        .unwrap_or("x")
}

/// Name stems in the style of the players of 2006.
const STEMS: &[&str] = &[
    "Dark", "Shadow", "Blade", "Kira", "Luna", "Nyx", "Rin", "Zero", "Ryu", "Sora", "Kai", "Mira",
    "Aki", "Neko", "Yuki", "Hikari", "Ace", "Fury", "Storm", "Frost", "Blaze", "Raven", "Ash",
    "Ember", "Jade", "Sky", "Nova", "Vex", "Rogue", "Cloud", "Leon", "Aria", "Lilith", "Seraph",
    "Tenshi", "Kuro", "Shiro", "Akuma", "Zeph", "Drako", "Lyra", "Faye", "Mika", "Ren", "Toki",
    "Pixel", "Bunny", "Cookie", "Mochi", "Pudding", "Sugar", "Candy", "Muffin", "Pocky", "Kitty",
    "Panda", "Bubble",
];

/// Second parts.
const TAILS: &[&str] = &[
    "", "", "", "x", "z", "chan", "kun", "sama", "ie", "y", "ito", "ra", "blade", "fire", "wing",
    "heart", "star", "moon", "boi", "girl", "lord", "fang", "soul", "angel", "neko", "dragon",
    "knight", "mage",
];

/// The name of bot `index`, try `attempt` (a refused name gets another one).
pub fn name(index: u32, attempt: u32) -> String {
    let r = mix(u64::from(index) << 8 | u64::from(attempt));
    let stem = pick(STEMS, r);
    let tail = pick(TAILS, r >> 16);
    let mut n = format!("{stem}{tail}");
    match (r >> 32) % 6 {
        0 => n = format!("xX{n}Xx"),
        1 | 2 => n.push_str(&((r >> 40) % 100).to_string()),
        3 if attempt == 0 => n = n.to_lowercase(),
        _ => {}
    }
    if attempt > 0 {
        n.push_str(&(attempt + (r as u32 % 7)).to_string());
    }
    // the server allows 4..=16 bytes (`validate_character_name`)
    n.truncate(14);
    while n.len() < 4 {
        n.push('x');
    }
    n
}

/// How a bot plays: the noobs and the pros of a 2006 server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Wanders, fights what is in front of it, rests late, odd stats.
    Noob,
    /// Plays normally.
    Casual,
    /// Fights monsters of its level, rests early, a clean build.
    Pro,
}

/// A bot's personality.
#[derive(Clone, Copy, Debug)]
pub struct Personality {
    /// The kind.
    pub kind: Kind,
    /// Stat weights STR, STA, DEX, INT (the next point goes to the stat furthest below its share).
    pub build: [u32; 4],
    /// Rest when the HP falls below this share of the maximum.
    pub rest_below: f32,
    /// The highest monster level above its own that it attacks.
    pub level_margin: u32,
    /// The most levels below its own a monster may be (the game's EXP falls to 70 % at 1-2 below, 40 % at 3-4, 10 % from 5).
    pub level_below: u32,
    /// The monster level it likes best, relative to its own: its grounds are picked closest to this.
    pub level_ideal: i32,
    /// 0 male, 1 female.
    pub sex: u32,
}

/// The personality of bot `index`.
pub fn personality(index: u32) -> Personality {
    let r = mix(0xB07 ^ u64::from(index));
    let kind = match r % 10 {
        0..=2 => Kind::Noob,
        3..=7 => Kind::Casual,
        _ => Kind::Pro,
    };
    let build = match (kind, (r >> 8) % 4) {
        // a noob puts points anywhere
        (Kind::Noob, _) => [
            1 + (r >> 12) as u32 % 4,
            1 + (r >> 16) as u32 % 4,
            1 + (r >> 20) as u32 % 4,
            1 + (r >> 24) as u32 % 4,
        ],
        (_, 0) => [3, 1, 1, 0], // melee, strength
        (_, 1) => [2, 2, 1, 0], // melee, sturdy
        (_, 2) => [1, 1, 3, 0], // dexterity (later a bow or yoyo)
        _ => [0, 1, 1, 3],      // a future magician
    };
    // the bands of the user (2026-12-04, `decisions.md`): a pro hunts at its level or one or two above, never below (up to four above
    // with a healer or a party: later); a casual around its level (one above to two below, its own level best); a noob a level or two
    // below, sometimes at its level
    let (rest_below, level_margin, level_below, level_ideal) = match kind {
        Kind::Noob => (0.2, 0, 2, -1),
        Kind::Casual => (0.35, 1, 2, 0),
        Kind::Pro => (0.5, 2, 0, 1),
    };
    Personality {
        kind,
        build,
        rest_below,
        level_margin,
        level_below,
        level_ideal,
        sex: (r >> 28) as u32 & 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_stable_and_fit() {
        for i in 0..2000 {
            let n = name(i, 0);
            assert_eq!(n, name(i, 0));
            assert!((4..=16).contains(&n.len()), "{n}");
            assert!(n.bytes().all(|b| b.is_ascii_alphanumeric()), "{n}");
            assert!(!n.as_bytes()[0].is_ascii_digit(), "{n}");
            assert_ne!(n, name(i, 1));
        }
    }
}
