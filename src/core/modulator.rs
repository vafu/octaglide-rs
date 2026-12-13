//! Modulation: trigger policy, timed output, and the shape (level) trait.

use enum_dispatch::enum_dispatch;

use crate::core::{ClockState, OutputEvents};
// `#[enum_dispatch]` on a trait generates impls for every enum linked to it,
// so that enum must be nameable here.
use crate::core::consumers::{Glider, ModLaneConsumer, Noop, Octave, Quantizer, SlotConsumer};

/// How a lane starts and repeats.
///
/// Each variant carries the two facts that define it, so there is no separate
/// `impl` restating the same bit twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Starts on a note press and runs one cycle.
    NoteOnce { note_trigger: bool, looping: bool },
    /// Starts on a note press and repeats.
    NoteLoop { note_trigger: bool, looping: bool },
    /// Runs continuously from construction and repeats.
    FreeLoop { note_trigger: bool, looping: bool },
}

impl Trigger {
    pub const NOTE_ONCE: Self = Self::NoteOnce {
        note_trigger: true,
        looping: false,
    };
    pub const NOTE_LOOP: Self = Self::NoteLoop {
        note_trigger: true,
        looping: true,
    };
    pub const FREE_LOOP: Self = Self::FreeLoop {
        note_trigger: false,
        looping: true,
    };

    /// Whether a cycle restarts after it completes.
    pub const fn loops(self) -> bool {
        match self {
            Self::NoteOnce { looping, .. }
            | Self::NoteLoop { looping, .. }
            | Self::FreeLoop { looping, .. } => looping,
        }
    }

    /// Whether a cycle needs a note press to start.
    pub const fn note_triggered(self) -> bool {
        match self {
            Self::NoteOnce { note_trigger, .. }
            | Self::NoteLoop { note_trigger, .. }
            | Self::FreeLoop { note_trigger, .. } => note_trigger,
        }
    }

    pub const fn index(self) -> u8 {
        match self {
            Self::NoteOnce { .. } => 0,
            Self::NoteLoop { .. } => 1,
            Self::FreeLoop { .. } => 2,
        }
    }

    pub const fn from_index(index: u8) -> Self {
        match index {
            1 => Self::NOTE_LOOP,
            2 => Self::FREE_LOOP,
            _ => Self::NOTE_ONCE,
        }
    }

    pub const COUNT: u8 = 3;
}

/// Parameter surface shared by consumers and modulation shapes.
///
/// The UI addresses a consumer's parameters by slot; both a slot occupant and
/// the shape it delegates to expose the same surface. Modes are a separate
/// capability ([`Switchable`]) because a modulation *is* a mode, not a thing
/// with modes.
#[enum_dispatch]
pub trait Controllable {
    /// Current normalized value at a physical control address, if declared.
    ///
    /// Addresses are the hardware's, not a parameter index: `0..=3` are the
    /// four sliders right to left, `4..=7` the same with the encoder held.
    /// Which parameter an address drives is the consumer's business.
    fn control_slot_value(&self, _control: u8) -> Option<f32> {
        None
    }

    /// Applies a normalized control value. Undeclared addresses are ignored.
    fn set_control(&mut self, _control: u8, _value: f32) {}

    /// Number of togglable controls this consumer exposes.
    fn toggle_count(&self) -> u8 {
        4
    }

    /// Current state of one togglable control.
    fn toggle(&self, _index: u8) -> bool {
        false
    }

    /// Applies one togglable control. Undeclared toggles are ignored.
    fn set_toggle(&mut self, _index: u8, _on: bool) {}
}

/// Which selectable axis an encoder turn addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeAxis {
    /// Plain encoder turn: the primary selection (e.g. shape).
    Main,
    /// Encoder-held turn: the secondary selection (e.g. trigger).
    Secondary,
}

/// A consumer whose selection is switchable across one or more mode axes.
///
/// The UI wraps indices; a consumer reports counts and applies absolute
/// indices. An axis with a zero count is not switchable.
#[enum_dispatch]
pub trait Switchable {
    fn mode_count(&self, _axis: ModeAxis) -> u8 {
        0
    }

    fn mode_index(&self, _axis: ModeAxis) -> u8 {
        0
    }

    fn set_mode(&mut self, _axis: ModeAxis, _index: u8) {}
}

/// Live playback state of one consumer, for display only.
///
/// This is a pure snapshot computed on demand; core keeps no notion of what is
/// being observed. The UI decides which consumer to query.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Activity {
    /// Nothing is moving (idle slot, finished cycle, passthrough).
    Idle,
    /// A free-running oscillator's cycle position, `0.0..1.0`.
    Lfo { phase: f32 },
    /// An envelope's stage index into its sequence, `0.0..1.0` progress within
    /// the stage (holds report `0.0`), and its output level `0.0..1.0`.
    Envelope {
        stage: u8,
        progress: f32,
        level: f32,
    },
}

/// A consumer that can report its live playback state.
///
/// The default is [`Activity::Idle`]: consumers without moving state opt out.
#[enum_dispatch]
pub trait Observable {
    fn activity(&self) -> Activity {
        Activity::Idle
    }
}

/// A slot occupant that produces timed output.
///
/// `advance` is called once per tick. Returning `None` means the consumer
/// produced nothing this tick.
#[enum_dispatch]
pub trait Timed {
    fn advance(&mut self, _delta_ms: u32) -> Option<OutputEvents> {
        None
    }
}

/// A modulation shape: pure level generation, driven by a lane's trigger.
///
/// `start` (re)begins a cycle (retrigger). `gate` reports whether notes are
/// held, independent of retrigger so free-running shapes can still park at
/// sustain. `advance` reports the current level, or `None` once the cycle has
/// finished. Shapes never see note events, only these lifecycle calls.
pub trait Modulation: Controllable {
    fn start(&mut self);

    fn gate(&mut self, open: bool);

    /// Tells the shape whether its trigger loops. Shapes that can run a single
    /// bounded cycle (the LFO) use this to decide when to report completion;
    /// shapes with intrinsic structure (the envelope) ignore it.
    fn set_looping(&mut self, _looping: bool) {}

    fn advance(&mut self, delta_ms: u32) -> Option<f32>;

    /// Applies a raw input CC value (0.0..=1.0) as a shape parameter.
    ///
    /// Shapes that do not accept an input CC keep the default no-op.
    fn apply_input(&mut self, _value: f32) {}

    /// Receives the transport tempo for the upcoming tick.
    fn set_clock(&mut self, _clock: ClockState) {}

    /// Switches between free-running rate and musical division.
    fn set_sync(&mut self, _on: bool) {}

    /// Aligns the shape to a transport restart.
    fn reset_clock(&mut self) {}
}
