//! The UI's three independent selection axes and the slot bridge.
//!
//! Core addresses a voice's consumers flat (`0..SLOT_COUNT`) and knows nothing
//! about sections. The UI presents that flat space as a grid of sections and
//! lanes; this module owns the mapping and keeps the axes independent so a
//! gesture can move one without disturbing the others.

use crate::core::{SLOT_COUNT, Slot, VoiceId};

use super::section::Section;

/// How many lanes each section groups.
pub(crate) const LANES_PER_SECTION: u8 = 4;

const _: () = assert!(SLOT_COUNT == LANES_PER_SECTION * Section::COUNT);

impl Slot {
    /// Flat address of the consumer at `lane` within `section`.
    ///
    /// The caller owns the `lane < LANES_PER_SECTION` bound; gestures take it
    /// from the lane buttons, which only address four lanes.
    pub const fn of(section: Section, lane: u8) -> Self {
        debug_assert!(lane < LANES_PER_SECTION);
        Self(section.index() * LANES_PER_SECTION + lane)
    }

    /// The section a flat slot belongs to.
    pub const fn section(self) -> Section {
        Section::from_index(self.0 / LANES_PER_SECTION)
    }

    /// The lane a flat slot occupies within its section.
    pub const fn lane(self) -> u8 {
        self.0 % LANES_PER_SECTION
    }
}

/// What the user currently has selected, as three independent axes.
///
/// `slot()` is the only place the axes collapse into core's flat address, so a
/// gesture that changes one axis cannot accidentally reset another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub voice: VoiceId,
    pub section: Section,
    /// Lane within the section, `0..LANES_PER_SECTION`.
    pub lane: u8,
}

impl Selection {
    /// The flat consumer this selection addresses.
    pub const fn slot(self) -> Slot {
        Slot::of(self.section, self.lane)
    }
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            voice: VoiceId(0),
            section: Section::Modulation,
            lane: 0,
        }
    }
}
