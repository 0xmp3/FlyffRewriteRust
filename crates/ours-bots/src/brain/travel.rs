//! Behaviour: go to another continent when this one has no ground for it.
//!
//! Empty: it belongs to #184. It has its place in the order already ([`super`]) and passes every tick on.

use super::{Behaviour, Mind};
use crate::types::{Actions, View};

/// See the module.
#[derive(Default)]
pub struct Travel;

impl Behaviour for Travel {
    fn name(&self) -> &'static str {
        "travel"
    }

    fn step(&mut self, _: &View, _: &mut Mind) -> Option<Actions> {
        None
    }
}
