//! Behaviour: change the job at level 15.
//!
//! Empty: it belongs to #183. It has its place in the order already ([`super`]) and passes every tick on.

use super::{Behaviour, Mind};
use crate::types::{Actions, View};

/// See the module.
#[derive(Default)]
pub struct Jobs;

impl Behaviour for Jobs {
    fn name(&self) -> &'static str {
        "jobs"
    }

    fn step(&mut self, _: &View, _: &mut Mind) -> Option<Actions> {
        None
    }
}
