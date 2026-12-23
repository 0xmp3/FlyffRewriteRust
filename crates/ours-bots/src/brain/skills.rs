//! Behaviour: spend skill points, and keep the bot's own buffs up between fights.
//!
//! Empty: it belongs to #180. It has its place in the order already ([`super`]) and passes every tick on.

use super::{Behaviour, Mind};
use crate::types::{Actions, View};

/// See the module.
#[derive(Default)]
pub struct Skills;

impl Behaviour for Skills {
    fn name(&self) -> &'static str {
        "skills"
    }

    fn step(&mut self, _: &View, _: &mut Mind) -> Option<Actions> {
        None
    }
}
