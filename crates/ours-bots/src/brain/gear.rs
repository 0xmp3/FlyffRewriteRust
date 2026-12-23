//! Behaviour: wear what is better than what it has on.
//!
//! Empty: it belongs to #182. It has its place in the order already ([`super`]) and passes every tick on.

use super::{Behaviour, Mind};
use crate::types::{Actions, View};

/// See the module.
#[derive(Default)]
pub struct Gear;

impl Behaviour for Gear {
    fn name(&self) -> &'static str {
        "gear"
    }

    fn step(&mut self, _: &View, _: &mut Mind) -> Option<Actions> {
        None
    }
}
