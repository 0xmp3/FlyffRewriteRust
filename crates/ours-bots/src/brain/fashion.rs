//! Behaviour: wear a costume (#214). **It does nothing yet.**
//!
//! What it will need is there: who wears one (`Shared::finery`, [`luck`] for [`Ask::Costume`]), the server that gives it for good
//! ([`Action::GiveFinished`]), and the parts beside those of the armour (`PARTS_HAT`, `PARTS_CLOTH`, `PARTS_GLOVE`, `PARTS_BOOTS`).
//!
//! [`luck`]: crate::roster::classes::luck
//! [`Ask::Costume`]: crate::roster::classes::Ask::Costume
//! [`Action::GiveFinished`]: crate::types::Action::GiveFinished

use super::{Behaviour, Mind};
use crate::types::{Actions, View};

/// See the module.
#[derive(Default)]
pub struct Fashion;

impl Behaviour for Fashion {
    fn name(&self) -> &'static str {
        "fashion"
    }

    fn step(&mut self, _: &View, _: &mut Mind) -> Option<Actions> {
        None
    }
}
