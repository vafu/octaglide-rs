//! Teensy persistence.
//!
//! Flash programming on the Teensy is disabled until the FlexSPI IP-command
//! path has been validated on hardware: the first attempt could hang the core
//! loop during a save. The host simulator keeps the same state format, so the
//! model and restore logic stay testable; only the board backend is a no-op.

use crate::runtime::{StateStore};

#[derive(Debug)]
pub struct FlashStateStore;

impl StateStore for FlashStateStore {
    fn read(&self, _slot: u8, _out: &mut [u8]) -> Option<usize> {
        None
    }

    fn write(&self, _slot: u8, _data: &[u8]) -> bool {
        false
    }
}
