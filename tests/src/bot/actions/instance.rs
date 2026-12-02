//! Instance dungeons (task tests-m7, WP-TEST-26; Plan/22 §8): the entry portals are regions of the town worlds; a character inside the rect of a portal
//! triggers the entry (`fidelity.instance_enter_immediate`: he stands in the dungeon world, layer = party id, one tick after his own trigger). The bot
//! gets into the rect with a game-master teleport (`/te <world> x z`, a position inside the rect triggers like a walk does); the layer comes from the
//! console `/where <name>` (`"<name>: world W layer L pos (..)"`), refusals from the defined texts.

use super::event::EventReceipt;
use crate::bot::{Bot, BotError};

/// A dungeon entry portal of the real data (region `pos` and rect of the town world; the dungeon world and its arrival).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Portal {
    /// The name of the dungeon in `PartyDungeon.lua`.
    pub name: &'static str,
    /// The town world that holds the portal.
    pub from_world: u32,
    /// A point inside the rect (the region position).
    pub at: (f32, f32),
    /// The rect `(x1, z1, x2, z2)`.
    pub rect: (f32, f32, f32, f32),
    /// The dungeon world.
    pub world: u32,
    /// The arrival position in the dungeon world.
    pub arrival: (f32, f32, f32),
}

/// `WI_DUNGEON_SA_TA2`: from DuSaTemple (204) into world 205, level 60-129, MIDBOSS `MI_IBLDANDISHER` and BOSS `MI_IBLLINESS` at (458, 2, 465).
pub const SA_TA2: Portal = Portal {
    name: "WI_DUNGEON_SA_TA2",
    from_world: 204,
    at: (1077.8, 1345.3),
    rect: (1077.8, 1345.3, 1077.8, 1345.3),
    world: 205,
    arrival: (410.0, 3.0, 416.0),
};

/// `WI_DUNGEON_KRRR`: from Madrigal into world 220, level 80-129, MIDBOSS `MI_CLOCKWORK1` and BOSS `MI_LOADCLOCKWORK`.
pub const KRRR: Portal = Portal {
    name: "WI_DUNGEON_KRRR",
    from_world: 1,
    at: (3890.0, 4146.0),
    rect: (3882.0, 4138.0, 3898.0, 4154.0),
    world: 220,
    arrival: (271.0, 150.0, 101.0),
};

/// The parsed answer of the console `/where <name>`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Where {
    /// The world.
    pub world: u32,
    /// The layer.
    pub layer: i32,
    /// The position.
    pub pos: (f32, f32, f32),
}

/// Parses `"<name>: world W layer L pos (x, y, z)"` (the console form of `gm::cmd::move_::where_cmd`); `None` for any other text.
pub fn parse_where(line: &str) -> Option<Where> {
    let rest = line.split_once(": world ")?.1;
    let (world, rest) = rest.split_once(" layer ")?;
    let (layer, rest) = rest.split_once(" pos ")?;
    let nums: Vec<f32> = rest
        .trim()
        .trim_matches(|c| c == '(' || c == ')')
        .split(',')
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    let [x, y, z] = nums[..] else {
        return None;
    };
    Some(Where {
        world: world.trim().parse().ok()?,
        layer: layer.trim().parse().ok()?,
        pos: (x, y, z),
    })
}

impl Bot {
    /// Leaves the party (`PartyLeaveReq`-equivalent of the M5 actions) and reports what the server said: used by the instance scenario to start the 3 minute
    /// kick timer of the removed member.
    pub async fn instance_party_leave(&mut self) -> Result<EventReceipt, BotError> {
        self.catch_up().await?;
        let wallet_before = self.items.gold();
        let receipt = self.mark();
        self.party_leave().await?;
        self.run_frames(45).await?;
        Ok(EventReceipt {
            receipt,
            wallet_before,
            wallet_after: self.items.gold(),
            texts: self.texts_since(receipt),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_where_line_is_parsed() {
        let w = parse_where("Instbota: world 220 layer 7 pos (271.5, 150.0, 101.25)").unwrap();
        assert_eq!((w.world, w.layer), (220, 7));
        assert_eq!(w.pos, (271.5, 150.0, 101.25));
        let w = parse_where("Xan: world 1 layer 0 pos (6971.98, 99.8, 3336.88)").unwrap();
        assert_eq!((w.world, w.layer), (1, 0));
        assert!(parse_where("Nobody is not online").is_none());
        assert!(parse_where("Xan: world x layer 0 pos (1, 2, 3)").is_none());
        assert!(parse_where("Xan: world 1 layer 0 pos (1, 2)").is_none());
    }

    #[test]
    fn the_portals_have_the_rect_of_the_notes() {
        assert_eq!(KRRR.rect, (3882.0, 4138.0, 3898.0, 4154.0));
        let (x1, z1, x2, z2) = KRRR.rect;
        assert!(KRRR.at.0 > x1 && KRRR.at.0 < x2 && KRRR.at.1 > z1 && KRRR.at.1 < z2);
        assert_eq!((SA_TA2.from_world, SA_TA2.world), (204, 205));
    }
}
