//! Quantizer: snaps incoming notes to a scale.

use crate::core::scales::{
    BANK_COUNT, BANKS, ROOT_COUNT, ROOT_NAMES, ScaleDef, ScaleLibrary, nearest_pitch,
    split_key_detune,
};
use crate::core::{
    Controllable, Input, Observable, OutputEvents, QuantizerText, Switchable, Timed,
};

use super::Mutator;

/// Physical control addresses this consumer interprets.
const ROOT: u8 = 3;
const SCALE: u8 = 2;
const BANK: u8 = 6;

/// Selects a root, a bank, and a scale within that bank, and rewrites every
/// note edge onto the nearest degree of the resolved scale.
#[derive(Debug)]
pub struct Quantizer {
    root_index: u8,
    bank: u8,
    scale: u8,
    /// Resolved contents for `(bank, scale)`.
    def: ScaleDef,
}

impl Quantizer {
    pub fn new() -> Self {
        Self {
            root_index: 0,
            bank: 0,
            scale: 0,
            def: ScaleDef::EMPTY,
        }
    }

    /// Copies the selected scale's contents in and clamps stale indices.
    pub(crate) fn refresh(&mut self, library: &ScaleLibrary) {
        self.bank = self.bank.min(BANK_COUNT as u8 - 1);
        self.root_index = self.root_index.min(ROOT_COUNT - 1);
        let count = self.scale_count();
        if self.scale >= count {
            self.scale = count.saturating_sub(1);
        }
        if let Some(def) = library.get(self.bank, self.scale) {
            self.def = *def;
        }
    }

    pub(crate) fn text(&self) -> QuantizerText {
        let root_cents = self.root_index as i32 * 100;
        let mut notes = 0u16;
        let mut microtonal = !self.def.period_cents.is_multiple_of(100);
        let mut i = 0;
        while i < self.def.len() {
            let degree = self.def.degree(i).unwrap_or(0) as i32;
            if degree % 100 != 0 {
                microtonal = true;
            }
            let key = (root_cents + degree + 50) / 100;
            notes |= 1u16 << (key.rem_euclid(12) as u16);
            i += 1;
        }
        QuantizerText {
            root: ROOT_NAMES[self.root_index as usize],
            bank: BANKS[self.bank as usize].name,
            bank_short: BANKS[self.bank as usize].short,
            scale: self.def.name,
            scale_short: self.def.short,
            notes,
            root_pc: self.root_index,
            microtonal,
        }
    }

    fn scale_count(&self) -> u8 {
        BANKS[self.bank as usize].count() as u8
    }

    /// Nearest in-scale pitch for a MIDI key, as `(key, detune_cents)`.
    fn quantize_key(&self, note: u8) -> (u8, i16) {
        let root_cents = self.root_index as i32 * 100;
        let pitch = nearest_pitch(&self.def, root_cents, note as i32 * 100).clamp(0, 12700);
        split_key_detune(pitch)
    }
}

impl Default for Quantizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Mutator for Quantizer {
    const ACCEPTS_NOTES: bool = true;

    fn mutate(&mut self, input: &mut Input, _out: &mut OutputEvents) {
        match input {
            Input::Note(transition) => {
                let (key, detune) = self.quantize_key(transition.note);
                transition.note = key;
                transition.detune_cents = detune;
                if let Some(top) = transition.previous_top {
                    transition.previous_top = Some(self.quantize_key(top).0);
                }
                if let Some(top) = transition.new_top {
                    transition.new_top = Some(self.quantize_key(top).0);
                }
            }
            Input::ControlUpdate { control, value, .. } => {
                if matches!(*control, ROOT | SCALE | BANK) {
                    self.set_control(*control, *value);
                }
            }
            _ => {}
        }
    }
}

impl Controllable for Quantizer {
    fn control_slot_value(&self, control: u8) -> Option<f32> {
        match control {
            ROOT => Some(to_value(self.root_index, ROOT_COUNT)),
            SCALE => Some(to_value(self.scale, self.scale_count())),
            BANK => Some(to_value(self.bank, BANK_COUNT as u8)),
            _ => None,
        }
    }

    fn set_control(&mut self, control: u8, value: f32) {
        match control {
            ROOT => self.root_index = to_index(value, ROOT_COUNT),
            SCALE => self.scale = to_index(value, self.scale_count()),
            BANK => {
                self.bank = to_index(value, BANK_COUNT as u8);
                let count = self.scale_count();
                if self.scale >= count {
                    self.scale = count.saturating_sub(1);
                }
            }
            _ => {}
        }
    }
}

impl Timed for Quantizer {}

impl Observable for Quantizer {}

impl Switchable for Quantizer {}

/// Maps a normalized value onto one of `count` choices, endpoints exact.
fn to_index(value: f32, count: u8) -> u8 {
    if count <= 1 {
        return 0;
    }
    let span = (count - 1) as f32;
    libm::roundf(value.clamp(0.0, 1.0) * span) as u8
}

/// Inverse of [`to_index`], used as the pickup target.
fn to_value(index: u8, count: u8) -> f32 {
    if count <= 1 {
        0.0
    } else {
        index.min(count - 1) as f32 / (count - 1) as f32
    }
}
