//! What a finished set is: every piece a bot of some class and level has on when nothing is missing, with its upgrade, element
//! and cards (#214).
//!
//! No behaviour, and nothing is remembered: the same bot at the same level always has the same set. Two ask for it: whoever
//! sees to the gear of a bot that is playing, and the start of a new bot. So the two agree, and nothing is given twice.
//!
//! **Empty for now.**

use crate::types::{Action, BagItem, BotIndex, Class, Finery, Finish};
use flyff_data::GameData;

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
/// the job of [`grown_job`](crate::roster::classes::grown_job) and the weapons of
/// [`second_arms`](crate::roster::classes::second_arms). `finery`: whether sets are upgraded, and how many bots are maxed.
///
/// Everything the bot fights with has to be in it, arrows and the spare weapon too: in a new bot's start it takes the place of all
/// other gear ([`Start::finished`](crate::roster::levels::Start::finished)).
///
/// Empty: there is no such set, and the bot goes on with what the shops sell.
pub fn kit(
    data: &GameData,
    index: BotIndex,
    class: Class,
    sex: u8,
    level: u32,
    finery: &Finery,
) -> Vec<Piece> {
    // none is written yet
    let _ = (data, index, class, sex, level, finery);
    Vec::new()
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
