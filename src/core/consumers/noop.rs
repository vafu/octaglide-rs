//! The inert occupant of an unimplemented slot.

use crate::core::{Controllable, Input, OutputEvents, Switchable, Timed};

use super::{Consumer, Routing};

/// Forwards every event untouched. Used for the Reserved section and for any
/// slot that has no implementation yet.
#[derive(Debug)]
pub struct Noop;

impl Consumer for Noop {
    fn consume(&mut self, _input: &Input, _out: &mut OutputEvents) -> Routing {
        Routing::Forward
    }
}

impl Controllable for Noop {}

impl Timed for Noop {}

impl Switchable for Noop {}
