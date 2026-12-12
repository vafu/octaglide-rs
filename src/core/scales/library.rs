//! Mutable scale contents over the static bank schema.

use super::bank::{BANKS, MAX_SCALES, first};
use super::builtin::builtin_scales;
use super::def::ScaleDef;

#[derive(Clone, Debug, PartialEq)]
pub struct ScaleLibrary {
    scales: [ScaleDef; MAX_SCALES],
}

impl ScaleLibrary {
    pub const fn builtin() -> Self {
        Self {
            scales: builtin_scales(),
        }
    }

    /// The scale at `bank`/`scale`, or `None` for an undeclared slot.
    pub fn get(&self, bank: u8, scale: u8) -> Option<&ScaleDef> {
        let bank_def = BANKS.get(bank as usize)?;
        if scale as usize >= bank_def.count() {
            return None;
        }
        self.scales.get(first(bank as usize) + scale as usize)
    }
}
