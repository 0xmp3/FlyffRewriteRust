//! Behaviour: go to town, to sell and to buy.
//!
//! Empty: it belongs to #182. It has its place in the order already ([`super`]) and passes every tick on.

use super::{Behaviour, Mind};
use crate::types::{Actions, View};

/// See the module.
#[derive(Default)]
pub struct Supplies;

impl Behaviour for Supplies {
    fn name(&self) -> &'static str {
        "supplies"
    }

    fn step(&mut self, _: &View, _: &mut Mind) -> Option<Actions> {
        None
    }
}
