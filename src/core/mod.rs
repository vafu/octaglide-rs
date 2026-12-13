//! Core's semantic voice, consumer, and control model.

mod clock;
pub mod emission;
pub mod consumers;
mod control;
mod core;
mod modulator;
mod notes;
mod routing;
mod scales;
mod tempo;
mod voice;

use heapless::Vec;

use crate::output::OutputSender;

pub use self::emission::{LaneDemand, LaneScheduler, Resolution};
pub use self::clock::{
    Clock, DEFAULT_TICK_MS, lane_hires, set_lane_hires, set_tick_ms, tick_ms,
};
#[cfg(test)]
pub use self::consumers::Mutator;
pub use self::consumers::envelope::params::{EnvelopeMode, EnvelopeParams, EnvelopeStageParams};
pub use self::consumers::lfo::LfoParams;
pub use self::consumers::{
    CONTROL_SLOTS, LaneMode, LevelWindow, SlotConsumer, TuringState, dac_level, division_for,
};
pub use self::modulator::{
    Activity, Controllable, ModeAxis, Modulation, Observable, Switchable, Timed, Trigger,
};
pub use self::notes::{HeldNotes, NoteKind, NoteTransition};
#[cfg(test)]
pub use self::routing::LANE_CC;
pub use self::routing::{Kind, LABELS, Routes, lane_cc};
#[cfg(test)]
pub use self::routing::{PATCH, ROUTES};
pub use self::scales::{FixedName, MAX_NAME};
pub use self::tempo::{ClockKind, ClockShared, ClockState};

#[cfg(target_os = "none")]
pub(crate) use control::normalize_adc_10bit;
pub(crate) use control::{from_u8, to_u8, u16_to_u8};

/// A semantic output produced by a voice or modulator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VoiceOutput {
    NoteOn {
        voice: VoiceId,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        voice: VoiceId,
        note: u8,
        velocity: u8,
    },
    /// -1.0..=1.0 of the configured bend range.
    PitchBend { voice: VoiceId, amount: f32 },
    /// 0.0..=1.0 control value for one of the voice's modulation outputs.
    Control {
        voice: VoiceId,
        lane: u8,
        value: f32,
        resolution: Resolution,
    },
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
    scales: scales::ScaleLibrary,
    clock: tempo::MidiClock,
    clock_source: Option<&'static tempo::ClockShared>,
    scheduler: emission::LaneScheduler,
}

/// Whether Core acted on an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Routed {
    Unhandled,
    Handled,
}

/// Semantic input consumed by Core.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Note(NoteTransition),
    ControlUpdate {
        voice: VoiceId,
        slot: Slot,
        /// Physical control address: slider index plus bank, `0..=7`.
        control: u8,
        value: f32,
    },
    /// A control change routed to a consumer. `value` is 0.0..=1.0.
    Control {
        voice: VoiceId,
        cc: u8,
        value: f32,
    },
    /// Incoming pitch bend, `-1.0..=1.0` of the configured bend range.
    PitchBend {
        voice: VoiceId,
        value: f32,
    },
    /// A MIDI clock tick or transport event, with its arrival time.
    Clock {
        kind: ClockKind,
        at_ms: u32,
    },
    /// One of a consumer's four togglable controls.
    Toggle {
        voice: VoiceId,
        slot: Slot,
        index: u8,
        on: bool,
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

/// Number of modulation lanes per voice.
pub const LANE_COUNT: usize = 4;

/// Resolved display names for a quantizer.
///
/// Names come from core because user scale names live only in the library.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuantizerText {
    pub root: &'static str,
    pub bank: &'static str,
    pub bank_short: &'static str,
    pub scale: FixedName<MAX_NAME>,
    pub scale_short: FixedName<MAX_NAME>,
    /// Semitone pitch classes present in the scale, for the piano roll.
    pub notes: u16,
    pub root_pc: u8,
    pub microtonal: bool,
}

/// Snapshot of one consumer for UI display.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConsumerSnapshot {
    pub kind: Kind,
    /// Current value of each physical control address, `0..CONTROL_SLOTS`.
    pub controls: [Option<f32>; CONTROL_SLOTS],
    /// Selected index on [Main, Secondary].
    pub modes: [u8; 2],
    /// Selectable count on [Main, Secondary]; zero means not switchable.
    pub mode_counts: [u8; 2],
    /// The four togglable controls, false when a consumer does not use them.
    pub toggles: [bool; 4],
    /// Resolved display names, for consumers that need them.
    pub text: Option<QuantizerText>,
    /// Live Turing buffer, when this consumer is a Turing lane.
    pub turing: Option<TuringState>,
}

/// Live status of one consumer plus its voice's lane summary.
///
/// This is a pure query result: core keeps no notion of which consumer is
/// "observed". The caller supplies the address, so the selection is the UI's
/// business and never core state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    /// Snapshot of the queried consumer, if its address is valid.
    pub consumer: Option<ConsumerSnapshot>,
    /// Live playback state of the queried consumer.
    pub activity: Activity,
    /// Current output level of each modulation lane on the queried voice.
    /// `None` means the lane is not producing a level.
    pub lanes: [Option<f32>; LANE_COUNT],
    /// Current tempo estimate, 120 BPM until a MIDI clock arrives.
    pub bpm: f32,
}

#[cfg(test)]
mod test;
