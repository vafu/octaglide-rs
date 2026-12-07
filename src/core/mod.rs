//! Core's semantic voice, consumer, and control model.

mod clock;
pub mod consumers;
mod control;
mod core;
mod modulator;
mod notes;
mod voice;

use heapless::Vec;

use crate::output::OutputSender;

pub use self::clock::Clock;
pub use self::consumers::{
    Consumer, ConsumerKind, Routing, SlotConsumer, CONTROL_SLOTS,
};
pub use self::modulator::{
    Controllable, Gate, ModeAxis, Modulation, NoteRole, Switchable, Timed, Trigger,
};
pub use self::consumers::envelope::params::{
    EnvelopeMode, EnvelopeParams, EnvelopeStageParams,
};
pub use self::consumers::lfo::{LfoParams, SHAPE_COUNT};
pub use self::notes::{HeldNotes, NoteKind, NoteTransition};

#[cfg(target_os = "none")]
pub(crate) use control::normalize_adc_10bit;

/// A semantic output produced by a voice or modulator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VoiceOutput {
    NoteOn { voice: VoiceId, note: u8, velocity: u8 },
    NoteOff { voice: VoiceId, note: u8, velocity: u8 },
    /// -1.0..=1.0 of the configured bend range.
    PitchBend { voice: VoiceId, amount: f32 },
    /// 0.0..=1.0 control value for one of the voice's modulation outputs.
    Control { voice: VoiceId, lane: u8, value: f32 },
}

/// Total addressable consumers per voice.
pub const SLOT_COUNT: u8 = 16;

/// Flat address of one consumer within a voice, `0..SLOT_COUNT`.
///
/// Core addresses consumers flat and opaque; grouping slots into sections is
/// the UI's business.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot(pub u8);

impl Slot {
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// Owns voices and their consumers.
pub struct Core {
    voices: Vec<Voice, MAX_VOICES>,
    output: OutputSender,
}

/// Semantic input consumed by Core.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Note(NoteTransition),
    ControlUpdate {
        voice: VoiceId,
        slot: Slot,
        control: u8,
        value: f32,
    },
    /// Select one of a consumer's modes by index. The UI owns wrapping.
    ModeSet {
        voice: VoiceId,
        slot: Slot,
        axis: ModeAxis,
        index: u8,
    },
}

/// Maximum semantic outputs passed between consumers in one step.
pub const OUTPUT_CAPACITY: usize = 8;
pub type OutputEvents = Vec<VoiceOutput, OUTPUT_CAPACITY>;

/// Physical voice: 16 addressable consumers plus its held-note stack.
///
/// Slots are flat and opaque to Core. Which consumer sits in which slot is a
/// default patch decided at construction; grouping them into sections is the
/// UI's business.
#[derive(Debug)]
pub struct Voice {
    pub(super) slots: [SlotConsumer; SLOT_COUNT as usize],
    pub(super) notes: HeldNotes,
}

pub const MAX_VOICES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoiceId(pub u8);

/// Snapshot of one consumer for UI display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConsumerSnapshot {
    pub kind: ConsumerKind,
    pub controls: [Option<f32>; CONTROL_SLOTS],
    /// Selected index on [Main, Secondary].
    pub modes: [u8; 2],
    /// Selectable count on [Main, Secondary]; zero means not switchable.
    pub mode_counts: [u8; 2],
}

#[cfg(test)]
mod test;
