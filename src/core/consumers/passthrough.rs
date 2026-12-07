//! The passthrough shape: a lane that claims its CC but emits it unchanged.
//!
//! It generates no level of its own; the lane re-emits the last input CC value
//! on its output lane instead.

use crate::core::{Controllable, Modulation};

/// Minimal shape: never produces a level.
#[derive(Debug)]
pub struct Passthrough;

impl Controllable for Passthrough {}

impl Modulation for Passthrough {
    fn start(&mut self) {}

    fn gate(&mut self, _open: bool) {}

    fn advance(&mut self, _delta_ms: u32) -> Option<f32> {
        None
    }
}
