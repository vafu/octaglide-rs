//! The inert occupant of an unimplemented slot.

use crate::core::{Controllable, Input, Observable, OutputEvents, Switchable, Timed};

use super::Mutator;

/// Leaves every input untouched. Used for the Reserved section and for any
/// slot that has no implementation yet.
#[derive(Debug)]
pub struct Noop;

impl Mutator for Noop {
    const ACCEPTS_NOTES: bool = false;

    fn mutate(&mut self, _input: &mut Input, _out: &mut OutputEvents) {}
}

impl Controllable for Noop {}

impl Timed for Noop {}

impl Switchable for Noop {}

impl Observable for Noop {}
