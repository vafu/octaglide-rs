//! Consumers: the addressable occupants of a voice's four sections.
//!
//! A consumer reacts to `Input`, exposes controls and modes to the UI (via
//! [`Controllable`]), and may produce timed output via [`Timed`]. Modulation
//! lanes additionally own a [`Modulation`] shape and a trigger policy.

use enum_dispatch::enum_dispatch;

use crate::core::{Controllable, Gate, Input, NoteRole, OutputEvents};

pub mod envelope;
pub(crate) mod glide;
mod lane;
mod noop;
mod octave;

pub use self::envelope::Envelope;
pub use self::glide::Glider;
pub use self::lane::{ModLaneConsumer, ModulationKind};
pub use self::noop::Noop;
pub use self::octave::Octave;

pub const CONTROL_SLOTS: usize = 8;

/// What a consumer decided to do with the input it received.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Routing {
    /// The event continues to the rest of the chain.
    Forward,
    /// The consumer handled the event; the chain stops here.
    Consumed,
}

/// Behaviour shared by every addressable consumer.
#[enum_dispatch]
pub trait Consumer: Controllable {
    /// Handles one semantic input addressed to this consumer.
    fn consume(&mut self, input: &Input, out: &mut OutputEvents) -> Routing;

    /// How this consumer takes part in the note fan-out.
    ///
    /// `Full` gets note events; `Gate` gets content-free gate edges; `None`
    /// is skipped. Addressed events (`ControlUpdate`, `ModeSet`) always reach
    /// their slot regardless of role.
    fn note_role(&self) -> NoteRole {
        NoteRole::None
    }

    /// Delivers a content-free gate edge. Only `Gate`-role consumers see these.
    fn gate(&mut self, _gate: Gate) {}
}

/// The 16 consumers of one voice: four sections of four slots.
#[enum_dispatch(Consumer, Timed, Controllable)]
#[derive(Debug)]
pub enum SlotConsumer {
    Noop(Noop),
    Octave(Octave),
    Glider(Glider),
    ModLane(ModLaneConsumer),
}

/// Stable identity of a consumer implementation, used in snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsumerKind {
    Noop,
    Octave,
    Glider,
    /// A modulation lane; the UI renders it as an envelope for now.
    ModTrigger,
}
