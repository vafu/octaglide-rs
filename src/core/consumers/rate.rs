//! Shared modulation rate: a speed slider and a multiplier, in Hz.

/// A free-running rate.
///
/// LFO and Turing share this so their speed and multiplier sliders behave
/// identically. A future tempo source only has to change `hz`, not the
/// consumers that own a `Rate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub speed: u8,
    pub speed_mult: u8,
}

impl Rate {
    pub const INITIAL: Self = Self {
        speed: 48,
        speed_mult: 0,
    };

    /// Base rate in Hz, exponential from 0.1 to 20 Hz across the slider.
    fn base_hz(&self) -> f32 {
        0.1 * libm::powf(200.0, crate::core::from_u8(self.speed))
    }

    /// Rate multiplier, exponential from 1 to 32.
    fn multiplier(&self) -> f32 {
        libm::powf(32.0, crate::core::from_u8(self.speed_mult))
    }

    pub fn hz(&self) -> f32 {
        self.base_hz() * self.multiplier()
    }

    pub fn period_ms(&self) -> f32 {
        1000.0 / self.hz()
    }
}
