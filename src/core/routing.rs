//! The compile-time patch and routing table.
//!
//! [`PATCH`] is the single declaration of which consumer occupies each slot.
//! [`ROUTES`] is built from it at compile time: the ordered list of slots that
//! receive notes, and the slot that owns each MIDI CC. An absent CC mapping
//! means the controller passes the message through raw.

use super::SLOT_COUNT;
use super::consumers::{Glider, ModLaneConsumer, Mutator, Noop, Octave, Quantizer};

/// The MIDI CC owned by each modulation lane.
pub const LANE_CC: [u8; 4] = [1, 2, 3, 4];

/// The CC a lane claims, or `None` for an invalid lane index.
pub const fn lane_cc(lane: u8) -> Option<u8> {
    if (lane as usize) < LANE_CC.len() {
        Some(LANE_CC[lane as usize])
    } else {
        None
    }
}

/// The CC list each lane claims, indexed by lane.
pub const LANE_CC_SLICES: [&[u8]; 4] = [&[LANE_CC[0]], &[LANE_CC[1]], &[LANE_CC[2]], &[LANE_CC[3]]];

/// Stable descriptor for one slot's occupant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Noop,
    Quantizer,
    Octave,
    Glider,
    ModLane { lane: u8 },
}

impl Kind {
    /// Whether this slot takes part in the note chain.
    ///
    /// Delegates to the concrete consumer's `Mutator::ACCEPTS_NOTES`.
    pub const fn accepts_notes(self) -> bool {
        match self {
            Self::Noop => <Noop as Mutator>::ACCEPTS_NOTES,
            Self::Quantizer => <Quantizer as Mutator>::ACCEPTS_NOTES,
            Self::Octave => <Octave as Mutator>::ACCEPTS_NOTES,
            Self::Glider => <Glider as Mutator>::ACCEPTS_NOTES,
            Self::ModLane { .. } => <ModLaneConsumer as Mutator>::ACCEPTS_NOTES,
        }
    }

    /// The CCs this slot claims.
    ///
    /// Delegates to the concrete consumer's `Mutator::OWNED_CCS`; a lane's
    /// ownership depends on its index, so it uses `owned_ccs_for`.
    pub const fn owned_ccs(self) -> &'static [u8] {
        match self {
            Self::Noop => <Noop as Mutator>::OWNED_CCS,
            Self::Quantizer => <Quantizer as Mutator>::OWNED_CCS,
            Self::Octave => <Octave as Mutator>::OWNED_CCS,
            Self::Glider => <Glider as Mutator>::OWNED_CCS,
            Self::ModLane { lane } => ModLaneConsumer::owned_ccs_for(lane),
        }
    }
}

/// The single patch declaration: slots 4/5 voicing, 8-11 modulation lanes.
pub const PATCH: [Kind; SLOT_COUNT as usize] = [
    // 0-3 Sequencing
    Kind::Quantizer,
    Kind::Noop,
    Kind::Noop,
    Kind::Noop,
    // 4-5 Voicing
    Kind::Octave,
    Kind::Glider,
    // 6-7 reserved
    Kind::Noop,
    Kind::Noop,
    // 8-11 Modulation (MOD1/MOD2 LFO, MOD3/MOD4 envelopes)
    Kind::ModLane { lane: 0 },
    Kind::ModLane { lane: 1 },
    Kind::ModLane { lane: 2 },
    Kind::ModLane { lane: 3 },
    // 12-15 reserved
    Kind::Noop,
    Kind::Noop,
    Kind::Noop,
    Kind::Noop,
];

/// Display label for each slot, chosen by the patch.
pub const LABELS: [&str; SLOT_COUNT as usize] = [
    // 0-3 Sequencing
    "Scale", "", "", "",
    // 4-5 Voicing
    "Octave", "Glide", "", "",
    // 8-11 Modulation
    "X", "Y", "Filter", "Amp",
    // 12-15 reserved
    "", "", "", "",
];

/// Note order and CC ownership derived from a patch.
pub struct Routes {
    /// Slot indices that receive notes, in processing order.
    pub note: [u8; SLOT_COUNT as usize],
    /// Number of valid entries in [`Routes::note`].
    pub note_len: u8,
    /// Slot that owns each CC, indexed by CC number.
    pub cc: [Option<u8>; 128],
}

impl Routes {
    /// Builds the routing table from a patch. Suitable for `const`.
    pub const fn build(patch: &[Kind; SLOT_COUNT as usize]) -> Self {
        let mut note = [0u8; SLOT_COUNT as usize];
        let mut note_len: u8 = 0;
        let mut cc = [None; 128];
        let mut slot = 0usize;
        while slot < SLOT_COUNT as usize {
            let kind = patch[slot];
            if kind.accepts_notes() {
                note[note_len as usize] = slot as u8;
                note_len += 1;
            }
            let owned = kind.owned_ccs();
            let mut index = 0usize;
            while index < owned.len() {
                cc[owned[index] as usize] = Some(slot as u8);
                index += 1;
            }
            slot += 1;
        }
        Self { note, note_len, cc }
    }

    /// The slot that owns `cc`, if any.
    pub const fn cc_slot(&self, cc: u8) -> Option<u8> {
        self.cc[cc as usize]
    }
}

/// Compile-time routing table for the default patch.
pub const ROUTES: Routes = Routes::build(&PATCH);
