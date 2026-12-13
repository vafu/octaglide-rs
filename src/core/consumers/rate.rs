//! Shared modulation rate: free-running Hz or a musical division.
//!
//! Divisions are measured in quarter-note beats.

use crate::core::ClockState;

/// One musical duration, measured in quarter-note beats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Division {
    pub label: &'static str,
    pub beats: f32,
}

/// Divisions offered by the synced rate control, slowest last.
pub const DIVISIONS: [Division; 18] = [
    Division {
        label: "1/64",
        beats: 1.0 / 16.0,
    },
    Division {
        label: "1/32T",
        beats: 1.0 / 12.0,
    },
    Division {
        label: "1/32",
        beats: 1.0 / 8.0,
    },
    Division {
        label: "1/16T",
        beats: 1.0 / 6.0,
    },
    Division {
        label: "1/16",
        beats: 1.0 / 4.0,
    },
    Division {
        label: "1/16D",
        beats: 3.0 / 8.0,
    },
    Division {
        label: "1/8T",
        beats: 1.0 / 3.0,
    },
    Division {
        label: "1/8",
        beats: 0.5,
    },
    Division {
        label: "1/8D",
        beats: 3.0 / 4.0,
    },
    Division {
        label: "1/4T",
        beats: 2.0 / 3.0,
    },
    Division {
        label: "1/4",
        beats: 1.0,
    },
    Division {
        label: "1/4D",
        beats: 1.5,
    },
    Division {
        label: "1/2T",
        beats: 4.0 / 3.0,
    },
    Division {
        label: "1/2",
        beats: 2.0,
    },
    Division {
        label: "1/2D",
        beats: 3.0,
    },
    Division {
        label: "1 bar",
        beats: 4.0,
    },
    Division {
        label: "2 bars",
        beats: 8.0,
    },
    Division {
        label: "4 bars",
        beats: 16.0,
    },
];

/// The division a speed slider selects when sync is on.
pub fn division_for(speed: u8) -> Division {
    // Match the free-run curve: bottom is slow, top is fast.
    let index = ((127 - speed) as usize * DIVISIONS.len()) / 128;
    let index = index.min(DIVISIONS.len() - 1);
    DIVISIONS[index]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    pub speed: u8,
    pub speed_mult: u8,
    /// When set, the speed controls select musical divisions, not Hz.
    pub sync: bool,
}

impl Rate {
    pub const INITIAL: Self = Self {
        speed: 48,
        speed_mult: 0,
        sync: false,
    };

    /// Base rate in Hz, exponential from 0.1 to 20 Hz across the slider.
    fn base_hz(&self) -> f32 {
        0.1 * libm::powf(200.0, crate::core::from_u8(self.speed))
    }

    /// Free-run multiplier, exponential from 1 to 32.
    fn multiplier(&self) -> f32 {
        libm::powf(32.0, crate::core::from_u8(self.speed_mult))
    }

    pub fn hz(&self) -> f32 {
        self.base_hz() * self.multiplier()
    }

    /// Synced multiplier: 1x, 2x or 4x.
    pub fn sync_multiplier(&self) -> f32 {
        match self.speed_mult {
            0..=42 => 1.0,
            43..=85 => 2.0,
            _ => 4.0,
        }
    }

    /// Cycles per second, in either mode.
    pub fn cycles_per_second(&self, clock: ClockState) -> f32 {
        if self.sync {
            if clock.bpm <= 0.0 {
                return 0.0;
            }
            clock.bpm / 60.0 / division_for(self.speed).beats * self.sync_multiplier()
        } else {
            self.hz()
        }
    }

    /// Length of one cycle or step, in quarter-note beats, when synced.
    pub fn cycle_beats(&self) -> f32 {
        division_for(self.speed).beats / self.sync_multiplier()
    }

    /// Period of one cycle or step in milliseconds, in either mode.
    pub fn period_ms(&self, clock: ClockState) -> f32 {
        if self.sync {
            if clock.bpm <= 0.0 {
                return f32::MAX;
            }
            60_000.0 * division_for(self.speed).beats / clock.bpm / self.sync_multiplier()
        } else {
            1_000.0 / self.hz()
        }
    }
}
