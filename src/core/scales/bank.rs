//! The static bank schema: which scale slots exist and in what order.
//!
//! Banks and their sizes are compile-time facts. Only the scale *contents* are
//! installed at runtime (built-ins at boot, SD overrides later), so nothing
//! here carries a counter that could drift from the table.

/// One bank: its name, parent scale, and the names of its scale slots.
///
/// `parent` is empty for a bank whose slots are filled from SD; such a bank
/// seeds its slots with the first built-in bank until real content arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BankDef {
    pub name: &'static str,
    pub period_cents: u16,
    pub parent: &'static [u16],
    pub modes: &'static [&'static str],
}

impl BankDef {
    pub const fn count(&self) -> usize {
        self.modes.len()
    }

    pub const fn is_builtin(&self) -> bool {
        !self.parent.is_empty()
    }
}

pub const BANKS: [BankDef; 5] = [
    BankDef {
        name: "Major",
        period_cents: 1200,
        parent: &[0, 200, 400, 500, 700, 900, 1100],
        modes: &[
            "Ionian",
            "Dorian",
            "Phrygian",
            "Lydian",
            "Mixolydian",
            "Aeolian",
            "Locrian",
        ],
    },
    BankDef {
        name: "Melodic Minor",
        period_cents: 1200,
        parent: &[0, 200, 300, 500, 700, 900, 1100],
        modes: &[
            "Melodic Minor",
            "Dorian b2",
            "Lydian Augmented",
            "Lydian Dominant",
            "Mixolydian b6",
            "Locrian nat2",
            "Altered",
        ],
    },
    BankDef {
        name: "Harmonic Minor",
        period_cents: 1200,
        parent: &[0, 200, 300, 500, 700, 800, 1100],
        modes: &[
            "Harmonic Minor",
            "Locrian #6",
            "Ionian #5",
            "Dorian #4",
            "Phrygian Dominant",
            "Lydian #2",
            "Altered Diminished",
        ],
    },
    BankDef {
        name: "Harmonic Major",
        period_cents: 1200,
        parent: &[0, 200, 400, 500, 700, 800, 1100],
        modes: &[
            "Harmonic Major",
            "Dorian b5",
            "Phrygian b4",
            "Lydian b3",
            "Mixolydian b2",
            "Lydian Aug #2",
            "Locrian bb7",
        ],
    },
    // Placeholder until SD loading lands; the built-in table seeds these slots
    // so that every declared slot always resolves to a playable scale.
    BankDef {
        name: "User",
        period_cents: 1200,
        parent: &[],
        modes: &[
            "User 1", "User 2", "User 3", "User 4", "User 5", "User 6", "User 7",
        ],
    },
];

pub const BANK_COUNT: usize = BANKS.len();

/// Flat index of the first scale in `bank`, summed from the declared counts.
pub const fn first(bank: usize) -> usize {
    let mut i = 0;
    let mut at = 0;
    while i < bank && i < BANK_COUNT {
        at += BANKS[i].count();
        i += 1;
    }
    at
}

pub const MAX_SCALES: usize = first(BANK_COUNT);
