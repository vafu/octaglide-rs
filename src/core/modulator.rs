//! Modulation: trigger policy, timed output, and the shape (level) trait.

use enum_dispatch::enum_dispatch;

use crate::core::OutputEvents;
// `#[enum_dispatch]` on a trait generates impls for every enum linked to it,
// so that enum must be nameable here.
use crate::core::consumers::SlotConsumer;

/// A content-free gate edge delivered to modulation lanes.
///
/// Core derives these from the held-note stack; lanes decide what to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// At least one note is held (a press arrived).
    Start,
    /// The last held note was released.
    Stop,
}

/// How a consumer participates in the note fan-out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteRole {
    /// Receives full note events (voicing consumers: octave, glide).
    Full,
    /// Receives only content-free [`Gate`] edges (modulation lanes).
    Gate,
    /// Receives nothing (inert slots).
    None,
}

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
    pub const NOTE_ONCE: Self = Self::NoteOnce { note_trigger: true, looping: false };
    pub const NOTE_LOOP: Self = Self::NoteLoop { note_trigger: true, looping: true };
    pub const FREE_LOOP: Self = Self::FreeLoop { note_trigger: false, looping: true };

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
    /// Current normalized value of a control slot, if the slot is declared.
    fn control_slot_value(&self, _control: u8) -> Option<f32> {
        None
    }

    /// Applies a normalized control value. Undeclared slots are ignored.
    fn set_control(&mut self, _control: u8, _value: f32) {}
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
}
