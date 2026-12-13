//! Mutators: the addressable occupants of a voice's four sections.
//!
//! A mutator rewrites an [`Input`] in place or emits auxiliary output. It may
//! also expose controls and modes to the UI (via [`Controllable`]) and produce
//! timed output via [`Timed`]. Modulation lanes additionally own a
//! [`Modulation`] shape and a trigger policy.

use enum_dispatch::enum_dispatch;

use crate::core::{Controllable, Input, OutputEvents};

pub mod envelope;
pub(crate) mod glide;
mod lane;
pub mod lfo;
mod noop;
mod octave;
mod passthrough;
mod quantizer;
mod rate;
mod turing;
mod window;

pub use self::glide::Glider;
pub use self::lane::{LaneMode, ModLaneConsumer};
pub use self::noop::Noop;
pub use self::octave::Octave;
pub use self::quantizer::Quantizer;
pub use self::rate::division_for;
pub use self::window::LevelWindow;
pub use self::turing::{TuringState, dac_level};

/// One address per physical control: four sliders times two banks.
pub const CONTROL_SLOTS: usize = 8;

/// Behaviour shared by every addressable occupant.
///
/// `mutate` receives one owned input. Note mutators rewrite the transition in
/// place; the runner emits the final note exactly once after the chain. `out`
/// carries auxiliary output only (pitch bends, slide notes, re-emitted CCs).
///
/// Each implementation declares what it needs. [`crate::core::ROUTES`] is
/// derived from these declarations via [`crate::core::Kind`].
pub trait Mutator: Controllable {
    /// Whether this mutator takes part in the ordered note chain.
    const ACCEPTS_NOTES: bool = false;

    /// Fixed CCs this mutator claims. Lanes override this per instance via
    /// [`ModLaneConsumer::owned_ccs_for`].
    const OWNED_CCS: &'static [u8] = &[];

    /// Applies this mutator to one input.
    ///
    /// Note mutators rewrite the transition in place; the runner emits the
    /// final note.
    fn mutate(&mut self, input: &mut Input, out: &mut OutputEvents);
}

/// The 16 mutators of one voice: four sections of four slots.
#[enum_dispatch(Timed, Controllable, Switchable, Observable)]
#[derive(Debug)]
pub enum SlotConsumer {
    Noop(Noop),
    Octave(Octave),
    Glider(Glider),
    ModLane(ModLaneConsumer),
    Quantizer(Quantizer),
}

impl Mutator for SlotConsumer {
    fn mutate(&mut self, input: &mut Input, out: &mut OutputEvents) {
        match self {
            Self::Noop(inner) => inner.mutate(input, out),
            Self::Octave(inner) => inner.mutate(input, out),
            Self::Glider(inner) => inner.mutate(input, out),
            Self::ModLane(inner) => inner.mutate(input, out),
            Self::Quantizer(inner) => inner.mutate(input, out),
        }
    }
}
