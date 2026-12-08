//! Canned party chat (phase 4 of the party plan, `notes/playerbots.md`, "Session 46", item 6): a bot in a party now and then says
//! a short line of the era in party chat when something happens to it: a level ("lvl!"), a shop trip ("brb pots"), low HP in a
//! fight ("heal pls"), a healer out of MP ("oom"), death ("rez pls") and the thanks after a Resurrection ("ty"). Rare on purpose
//! (the user: "basic canned lines, rare"): each kind has a chance and a cool-down, and a bot says nothing for [`GAP_FRAMES`] after
//! any line. The chances scale with `bots.party_chatter` (percent; 0 = off: the user, 2026-12-09, a toggle on the Play settings
//! page, so that a later LLM voice can take their place or speak beside them). The LLM hooks may call [`say`] too.

use crate::bot::{Bot, BotError};

/// Nothing more from a bot for this long after any of its lines (20 s).
const GAP_FRAMES: u64 = 60 * 20;

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// It levelled.
    LevelUp,
    /// It goes shopping.
    Shop,
    /// Low HP in a fight.
    LowHp,
    /// A healer out of MP.
    Oom,
    /// It died.
    Dead,
    /// It took a Resurrection.
    Revived,
}

impl Event {
    /// The chance to speak, and the cool-down of the kind in frames.
    fn odds(self) -> (f32, u64) {
        match self {
            Self::LevelUp => (0.7, 0),
            Self::Shop => (0.8, 60 * 60),
            Self::LowHp => (0.4, 60 * 60),
            Self::Oom => (0.5, 60 * 90),
            Self::Dead => (0.6, 60 * 30),
            Self::Revived => (0.6, 60 * 30),
        }
    }

    fn index(self) -> usize {
        self as usize
    }

    /// The lines of the kind.
    pub fn lines(self) -> &'static [&'static str] {
        match self {
            Self::LevelUp => &["lvl!", "lvl up :D", "yay lvl", "lvl ^^"],
            Self::Shop => &["brb pots", "brb shop", "brb need pots", "brb town"],
            Self::LowHp => &["heal pls", "heal!", "hp low", "heal me pls"],
            Self::Oom => &["oom", "no mp", "oom brb", "need mp"],
            Self::Dead => &["rez pls", "dead lol", "rez?", "ugh died"],
            Self::Revived => &["ty", "thx", "ty for rez", "ty :)"],
        }
    }
}

/// When the bot last spoke, overall and per kind.
#[derive(Debug, Default)]
pub struct Chatter {
    last: Option<u64>,
    kinds: [Option<u64>; 6],
}

impl Chatter {
    /// The line for `e` at frame `now`, if the bot speaks: `roll` and `pick` are its dice (0..1, any); `rate`: the chances in
    /// percent (`bots.party_chatter`; 0: never).
    pub fn line(
        &mut self,
        e: Event,
        now: u64,
        roll: f32,
        pick: u64,
        rate: u32,
    ) -> Option<&'static str> {
        let (chance, cool) = e.odds();
        let chance = (chance * rate as f32 / 100.0).min(1.0);
        if rate == 0
            || self.last.is_some_and(|t| now < t + GAP_FRAMES)
            || self.kinds[e.index()].is_some_and(|t| now < t + cool)
        {
            return None;
        }
        // the cool-down runs from the event, spoken or not: a bot at 20 % HP does not roll again every round
        self.kinds[e.index()] = Some(now);
        if roll >= chance {
            return None;
        }
        self.last = Some(now);
        let lines = e.lines();
        lines.get(pick as usize % lines.len()).copied()
    }
}

/// Says the line for `e` in party chat when the bot is in a party and its dice say so.
pub async fn say(
    b: &mut Bot,
    c: &mut Chatter,
    e: Event,
    roll: f32,
    pick: u64,
    rate: u32,
) -> Result<(), BotError> {
    if !super::party::in_party(b) {
        return Ok(());
    }
    if let Some(text) = c.line(e, b.frame(), roll, pick, rate) {
        b.party_say(text).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rare_and_spaced() {
        let mut c = Chatter::default();
        // a failed roll says nothing and starts the kind's cool-down
        assert_eq!(c.line(Event::LowHp, 100, 0.9, 0, 100), None);
        assert_eq!(c.line(Event::LowHp, 200, 0.0, 0, 100), None);
        // another kind speaks
        assert_eq!(c.line(Event::Shop, 300, 0.0, 0, 100), Some("brb pots"));
        // the gap after any line
        assert_eq!(c.line(Event::LevelUp, 400, 0.0, 0, 100), None);
        assert_eq!(
            c.line(Event::LevelUp, 300 + GAP_FRAMES, 0.0, 1, 100),
            Some("lvl up :D")
        );
        // the low-HP cool-down is over after a minute
        assert!(
            c.line(Event::LowHp, 100 + 60 * 60 + GAP_FRAMES, 0.0, 0, 100)
                .is_some()
        );
    }
}
