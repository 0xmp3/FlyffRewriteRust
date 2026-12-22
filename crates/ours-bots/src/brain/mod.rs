//! The brain: decides what a bot does. A list of behaviours, one per file, asked in order of priority (#163).

pub mod death;
pub mod fight;
pub mod hunt;
pub mod loot;
pub mod points;
pub mod rest;

use crate::types::{Actions, View};

/// One thing a bot does (fight, loot, rest ...), as a small state that takes a step per tick.
///
/// Each tick the behaviours are asked in order of priority until one takes the tick; the ones after it are not asked.
/// So a behaviour cannot count on being asked every tick: it reads the time from [`View::tick`], and looks at the view
/// again before it goes on with what it had begun.
pub trait Behaviour: Send {
    /// Its name, for logs and tests.
    fn name(&self) -> &'static str;

    /// `None`: nothing to do, ask the next one. `Some`: this one takes the tick, also with no action in it (it waits
    /// for something, within a time limit of its own).
    fn step(&mut self, view: &View) -> Option<Actions>;
}
