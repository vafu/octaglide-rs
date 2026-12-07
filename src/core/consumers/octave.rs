//! Octave: a voicing mutator that transposes notes.

use crate::core::{
    Controllable, Input, NoteTransition, Observable, OutputEvents, Switchable, Timed,
};

use super::Mutator;

/// Shift in semitones, normalized across the full ±48 range.
const SHIFT_SPAN: f32 = 84.0;
const SHIFT_OFFSET: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OctaveControl {
    Shift,
}

impl OctaveControl {
    const MAP: [Option<OctaveControl>; crate::core::CONTROL_SLOTS] = [
        Some(OctaveControl::Shift),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    ];

    fn for_slot(slot: u8) -> Option<Self> {
        Self::MAP.get(slot as usize).copied().flatten()
    }
}

#[derive(Debug)]
pub struct Octave {
    shift: i8,
}

impl Octave {
    pub fn new() -> Self {
        Self { shift: 0 }
    }

    fn shifted_note(&self, note: u8) -> u8 {
        (note as i16 + self.shift as i16).clamp(0, 127) as u8
    }

    fn set(&mut self, control: OctaveControl, value: f32) {
        match control {
            OctaveControl::Shift => {
                self.shift = libm::roundf((value.clamp(0.0, 1.0) * SHIFT_SPAN) - SHIFT_OFFSET) as i8
            }
        }
    }

    fn get(&self, control: OctaveControl) -> f32 {
        match control {
            OctaveControl::Shift => (self.shift as f32 + SHIFT_OFFSET) / SHIFT_SPAN,
        }
    }
}

impl Mutator for Octave {
    const ACCEPTS_NOTES: bool = true;

    fn mutate(&mut self, input: &mut Input, _out: &mut OutputEvents) {
        match input {
            Input::Note(NoteTransition {
                note,
                previous_top,
                new_top,
                ..
            }) => {
                // Shift the whole transition so later voicing mutators see a
                // consistent note stack.
                *note = self.shifted_note(*note);
                if let Some(top) = previous_top {
                    *top = self.shifted_note(*top);
                }
                if let Some(top) = new_top {
                    *top = self.shifted_note(*top);
                }
            }
            Input::ControlUpdate { control, value, .. } => {
                if OctaveControl::for_slot(*control).is_some() {
                    self.set_control(*control, *value);
                }
            }
            _ => {}
        }
    }
}

impl Controllable for Octave {
    fn control_slot_value(&self, slot: u8) -> Option<f32> {
        OctaveControl::for_slot(slot).map(|control| self.get(control))
    }

    fn set_control(&mut self, slot: u8, value: f32) {
        if let Some(control) = OctaveControl::for_slot(slot) {
            self.set(control, value);
        }
    }
}

impl Timed for Octave {}

impl Observable for Octave {}

impl Switchable for Octave {}
