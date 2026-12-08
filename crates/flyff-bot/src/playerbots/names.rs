//! Generated names and personalities, drawn from the bot's index. The name only matters at the first creation (the character keeps
//! it); the personality is drawn once and then kept in `data/playerbots.json` ([`super::store`]), so a later change of the tables
//! below no longer gives an existing bot another archetype than the one its stats were spent for.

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Wanders, fights what is in front of it, rests late, odd stats.
    Noob,
    /// Plays normally.
    Casual,
    /// Fights monsters of its level, rests early, a clean build.
    Pro,
}

/// What a bot means to become: the second-job archetype it builds for from level 1 (the user's builds, 2026-12-04,
/// `notes/playerbots.md`, "The user's builds"). It decides the stats, the first job and the weapon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Archetype {
    /// Mercenary, strength: sword or axe.
    Blade,
    /// Mercenary, stamina: sword or axe and a shield.
    Knight,
    /// Acrobat, dexterity: a bow (a yoyo until the shops sell arrows).
    Ranger,
    /// Acrobat, strength and dexterity: a yoyo (STR drives the yoyo's damage).
    Jester,
    /// Magician, intelligence: a wand.
    Psykeeper,
    /// Magician, intelligence and stamina: a staff.
    Elementor,
    /// Assist, strength: knuckles and a shield ("fist and shield", the user's choice for now).
    Billposter,
    /// Assist, intelligence: a stick; buffs and heals later.
    Ringmaster,
    /// Assist, all intelligence: a stick; weak in fights, meant to be levelled by others for its buffs (needs parties).
    FullAssist,
}

impl Archetype {
    /// The share of the stat points (STR, STA, DEX, INT, percent), the user's numbers.
    pub fn build(self) -> [u32; 4] {
        match self {
            Archetype::Blade => [60, 20, 20, 0],
            Archetype::Knight => [30, 60, 10, 0],
            Archetype::Ranger => [0, 20, 80, 0],
            Archetype::Jester => [40, 20, 40, 0],
            Archetype::Psykeeper => [0, 20, 0, 80],
            Archetype::Elementor => [0, 40, 0, 60],
            Archetype::Billposter => [50, 30, 20, 0],
            Archetype::Ringmaster => [0, 30, 0, 70],
            Archetype::FullAssist => [0, 0, 0, 100],
        }
    }

    /// The first job (`JOB_*`).
    pub fn job(self) -> u32 {
        use flyff_common::defs::job::{JOB_ACROBAT, JOB_ASSIST, JOB_MAGICIAN, JOB_MERCENARY};
        match self {
            Archetype::Blade | Archetype::Knight => JOB_MERCENARY,
            Archetype::Ranger | Archetype::Jester => JOB_ACROBAT,
            Archetype::Psykeeper | Archetype::Elementor => JOB_MAGICIAN,
            Archetype::Billposter | Archetype::Ringmaster | Archetype::FullAssist => JOB_ASSIST,
        }
    }

    /// The second job (`JOB_*`, at level 60); a Full Assist becomes a Ringmaster.
    pub fn second_job(self) -> u32 {
        use flyff_common::defs::job::{
            JOB_BILLPOSTER, JOB_BLADE, JOB_ELEMENTOR, JOB_JESTER, JOB_KNIGHT, JOB_PSYCHIKEEPER,
            JOB_RANGER, JOB_RINGMASTER,
        };
        match self {
            Archetype::Blade => JOB_BLADE,
            Archetype::Knight => JOB_KNIGHT,
            Archetype::Ranger => JOB_RANGER,
            Archetype::Jester => JOB_JESTER,
            Archetype::Psykeeper => JOB_PSYCHIKEEPER,
            Archetype::Elementor => JOB_ELEMENTOR,
            Archetype::Billposter => JOB_BILLPOSTER,
            Archetype::Ringmaster | Archetype::FullAssist => JOB_RINGMASTER,
        }
    }

    /// It carries a shield beside a one-handed weapon: the Billposter and the Psykeeper always (a wand is one-handed and v6
    /// shields have no job; the user, 2026-12-08: "psykeepers missing shields"), the Knight until its second job (a Knight's
    /// skills all need a two-handed weapon, v6 `propSkill.txt` `dwHanded`).
    pub fn shield(self) -> bool {
        matches!(
            self,
            Archetype::Knight | Archetype::Billposter | Archetype::Psykeeper
        )
    }

    /// Every archetype, in the order of [`deal`]'s counts.
    pub const ALL: [Archetype; 9] = [
        Archetype::Blade,
        Archetype::Knight,
        Archetype::Ranger,
        Archetype::Jester,
        Archetype::Psykeeper,
        Archetype::Elementor,
        Archetype::Billposter,
        Archetype::Ringmaster,
        Archetype::FullAssist,
    ];

    /// Its share of the bots in percent: the Ringmaster 19, the other seven second jobs 11 each, the Full Assist 4 (the user,
    /// 2026-12-07: small while it needs parties to level). The Ringmaster was 12 like the others until session 46 (the user,
    /// 2026-12-08: "rms are too rare"; a party wants one and only the bots near the player are awake, 2 of 33 then). With the
    /// Full Assists, who become Ringmasters at 60, the Ringmaster line is 23 %.
    pub fn share(self) -> u32 {
        match self {
            Archetype::Ringmaster => 19,
            Archetype::FullAssist => 4,
            _ => 11,
        }
    }

    /// Every archetype's default share, in the order of [`Archetype::ALL`] (the server's `bots.share_*` settings start from it).
    pub fn shares() -> Shares {
        Archetype::ALL.map(|a| a.share())
    }

    /// Its place in [`Archetype::ALL`].
    pub fn slot(self) -> usize {
        Archetype::ALL.iter().position(|a| *a == self).unwrap_or(0)
    }
}

/// The weight of each archetype, by [`Archetype::slot`]: a class's share of the bots is its weight out of the sum (the defaults sum
/// to 100, so they read as percent). The server's play settings `bots.share_*` (session 46, the user: "a percentage for each
/// class").
pub type Shares = [u32; 9];

/// `shares` as dealt: all zero (nobody to deal) falls back to the defaults.
pub fn usable(shares: &Shares) -> Shares {
    if shares.iter().all(|s| *s == 0) {
        Archetype::shares()
    } else {
        *shares
    }
}

/// The archetype for a new bot `index`, dealt so that the classes keep their `shares` (weights, [`Shares`]): the one furthest
/// below its share of the bots so far (`counts`, by [`Archetype::slot`]) plus this one. Ties fall by a draw from the index, so a
/// world does not always start Blade, Knight, Ranger... (session 40: a free draw per bot gave 20 bots Blade 5, Knight 4 and one
/// Ranger). A class of weight 0 is never dealt.
pub fn deal(index: u32, counts: &[u32; 9], shares: &Shares) -> Archetype {
    let shares = usable(shares);
    let total = i64::from(shares.iter().sum::<u32>());
    let n = i64::from(counts.iter().sum::<u32>()) + 1;
    let mut best = Archetype::Blade;
    let mut key = (i64::MIN, 0u64);
    for a in Archetype::ALL {
        let w = i64::from(shares[a.slot()]);
        if w == 0 {
            continue;
        }
        // how far below its share, in 1/total of a bot
        let behind = w * n - total * i64::from(counts[a.slot()]);
        let k = (
            behind,
            mix(0xDEA1 ^ u64::from(index) << 8 ^ a.slot() as u64),
        );
        if k > key {
            key = k;
            best = a;
        }
    }
    best
}

/// A bot's personality.
#[derive(Clone, Copy, Debug)]
pub struct Personality {
    /// The kind.
    pub kind: Kind,
    /// What it builds for.
    pub archetype: Archetype,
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

/// What makes a bot this person: drawn once, then stored ([`super::store`]). The rest of a [`Personality`] (how it rests, which
/// monster levels it hunts) follows from the kind by today's code, so tuning reaches the existing bots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    /// The kind.
    pub kind: Kind,
    /// What it builds for.
    pub archetype: Archetype,
    /// Stat weights STR, STA, DEX, INT (a noob's are its archetype's with some noise).
    pub build: [u32; 4],
    /// 0 male, 1 female.
    pub sex: u32,
}

/// The identity of bot `index` with the archetype dealt to it ([`deal`]); the kind, the sex and a noob's noise are drawn from the
/// index.
pub fn draw_as(index: u32, archetype: Archetype) -> Identity {
    let r = mix(0xB07 ^ u64::from(index));
    let kind = match r % 10 {
        0..=2 => Kind::Noob,
        3..=7 => Kind::Casual,
        _ => Kind::Pro,
    };
    let mut build = archetype.build();
    if kind == Kind::Noob {
        // a noob follows its archetype loosely: up to 20 points of the hundred land anywhere
        for (i, w) in build.iter_mut().enumerate() {
            *w += (r >> (12 + 4 * i)) as u32 % 6;
        }
    }
    Identity {
        kind,
        archetype,
        build,
        sex: (r >> 28) as u32 & 1,
    }
}

impl Personality {
    /// The full personality of a stored identity.
    pub fn of(id: Identity) -> Personality {
        // the bands of the user (2026-12-04, `decisions.md`): a pro hunts at its level or one or two above, never below (up to four
        // above with a healer or a party: later); a casual around its level (one above to two below, its own level best); a noob a
        // level or two below, sometimes at its level
        let (rest_below, level_margin, level_below, level_ideal) = match id.kind {
            Kind::Noob => (0.2, 0, 2, -1),
            Kind::Casual => (0.35, 1, 2, 0),
            Kind::Pro => (0.5, 2, 0, 1),
        };
        Personality {
            kind: id.kind,
            archetype: id.archetype,
            build: id.build,
            rest_below,
            level_margin,
            level_below,
            level_ideal,
            sex: id.sex & 1,
        }
    }

    /// What is stored of it.
    pub fn identity(&self) -> Identity {
        Identity {
            kind: self.kind,
            archetype: self.archetype,
            build: self.build,
            sex: self.sex,
        }
    }
}

/// The identity bot `index` gets in a new world (bots `0..index` dealt before it; the store deals around the bots it keeps).
pub fn draw(index: u32) -> Identity {
    let mut counts = [0u32; 9];
    let shares = Archetype::shares();
    for i in 0..index {
        counts[deal(i, &counts, &shares).slot()] += 1;
    }
    draw_as(index, deal(index, &counts, &shares))
}

/// The personality of bot `index` in a new world (tests; the host reads the stored one).
pub fn personality(index: u32) -> Personality {
    Personality::of(draw(index))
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

    /// Every class gets its share in any first `n` bots (the Full Assist rounds to its 4 %).
    #[test]
    fn classes_are_dealt_evenly() {
        let mut counts = [0u32; 9];
        for i in 0..1000u32 {
            let a = draw(i).archetype;
            assert_eq!(a, deal(i, &counts, &Archetype::shares()));
            counts[a.slot()] += 1;
            let n = f64::from(i + 1);
            for b in Archetype::ALL {
                let want = n * f64::from(b.share()) / 100.0;
                let have = f64::from(counts[b.slot()]);
                assert!(
                    (have - want).abs() < 1.0,
                    "{b:?} {have} of {n}, want {want}"
                );
            }
        }
        // 20 bots: two or three of each other second job, three or four Ringmasters, one Full Assist
        let mut c = [0u32; 9];
        for i in 0..20 {
            c[draw(i).archetype.slot()] += 1;
        }
        assert!(c[..7].iter().all(|k| (2..=3).contains(k)), "{c:?}");
        assert!((3..=4).contains(&c[7]), "{c:?}");
        assert_eq!(c[8], 1, "{c:?}");
        assert_eq!(Archetype::shares().iter().sum::<u32>(), 100);
    }

    /// Weights of the user's own: any sum, a 0 deals none, all zero falls back to the defaults.
    #[test]
    fn dealt_by_the_given_weights() {
        let mut w = [0u32; 9];
        w[Archetype::Ringmaster.slot()] = 3;
        w[Archetype::Blade.slot()] = 1;
        let mut counts = [0u32; 9];
        for i in 0..40 {
            counts[deal(i, &counts, &w).slot()] += 1;
        }
        assert_eq!(counts[Archetype::Ringmaster.slot()], 30, "{counts:?}");
        assert_eq!(counts[Archetype::Blade.slot()], 10, "{counts:?}");
        assert_eq!(usable(&[0; 9]), Archetype::shares());
    }
}
