//! Turing Machine: a clocked shift register that can be locked into a loop.
//!
//! Every clock shifts the register one bit. The feedback bit comes from the
//! selected loop length, and is inverted with a probability set by the lock
//! control (the Music Thing "change" knob):
//!
//! * lock max  → no inversion, the loop repeats forever
//! * lock mid  → about half the bits invert, the loop never repeats
//! * lock min  → every bit inverts, the loop becomes a Mobius loop
//!
//! The output is an 8-bit DAC reading the newest stages, with the newest bit
//! as the most significant one (matching the module's expansion pinout). It
//! is mapped through a bottom/span window and smoothed between steps.

use crate::core::{ClockState, Controllable, Modulation, from_u8, to_u8};

use super::rate::Rate;
use super::window::LevelWindow;

/// Longest loop tap. Mobius mode doubles the period to 32 steps.
pub const MAX_LENGTH: u8 = 16;
/// Shortest loop tap.
pub const MIN_LENGTH: u8 = 2;
const RNG_SEED: u32 = 0x9E37_79B9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuringControl {
    Span,
    Length,
    Lock,
    Speed,
    Bottom,
    Smoothing,
    SpeedMult,
}

impl TuringControl {
    const MAP: [Option<TuringControl>; crate::core::CONTROL_SLOTS] = [
        Some(TuringControl::Span),      // 0 (rightmost)
        Some(TuringControl::Length),    // 1
        Some(TuringControl::Lock),      // 2
        Some(TuringControl::Speed),     // 3 (leftmost)
        Some(TuringControl::Bottom),    // 4
        None,                           // 5 (reserved)
        Some(TuringControl::Smoothing), // 6
        Some(TuringControl::SpeedMult), // 7
    ];

    fn for_slot(slot: u8) -> Option<Self> {
        Self::MAP.get(slot as usize).copied().flatten()
    }
}

/// Live state for the display: the current buffer and playhead position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuringState {
    pub register: u32,
    pub step: u8,
    pub length: u8,
    pub span: u8,
    pub bottom: u8,
    pub lock: u8,
}

/// The DAC level (0..=1) for a register state.
///
/// The module reads eight stages and wires the newest as the most significant
/// bit. Our register shifts the newest bit into bit 0, so the order is
/// reversed here. Loops shorter than eight stages keep full resolution by
/// using their own width.
pub fn dac_level(register: u32, length: u8) -> f32 {
    let width = length.clamp(1, 8);
    let raw = (register & ((1u32 << width) - 1)) as u8;
    let word = (raw.reverse_bits() >> (8 - width)) as u32;
    word as f32 / ((1u32 << width) - 1) as f32
}

#[derive(Debug)]
pub struct Turing {
    rate: Rate,
    lock: u8,
    length_index: u8,
    window: LevelWindow,
    smoothing: u8,
    register: u32,
    step: u8,
    elapsed_ms: f32,
    current: f32,
    target: f32,
    /// Output at the last clock, the start of the phase ramp.
    ramp_start: f32,
    /// One-pole state for the low-smoothness glide.
    lp_state: f32,
    rng: u32,
    looping: bool,
    steps_done: u32,
    finished: bool,
    clock: ClockState,
}

impl Turing {
    /// Turing changes at step boundaries; half a period keeps the smoothed
    /// ramp close without paying for every tick.
    pub(crate) fn demand_interval_ms(&self) -> u32 {
        let period = self.rate.period_ms(self.clock);
        (period / 2.0).max(1.0) as u32
    }

    pub fn new() -> Self {
        let mut turing = Self {
            rate: Rate::INITIAL,
            lock: 127,
            length_index: 7,
            window: LevelWindow::INITIAL,
            smoothing: 0,
            register: RNG_SEED & 0xFF,
            step: 0,
            elapsed_ms: 0.0,
            current: 0.0,
            target: 0.0,
            ramp_start: 0.0,
            lp_state: 0.0,
            rng: RNG_SEED,
            looping: false,
            steps_done: 0,
            finished: false,
            clock: ClockState::UNKNOWN,
        };
        turing.target = turing.level_for(turing.register);
        turing.current = turing.target;
        turing.ramp_start = turing.target;
        turing.lp_state = turing.target;
        turing
    }

    pub fn length(&self) -> u8 {
        self.length_index + 1
    }

    pub fn state(&self) -> TuringState {
        TuringState {
            register: self.register,
            step: self.step,
            length: self.length(),
            span: self.window.span,
            bottom: self.window.bottom,
            lock: self.lock,
        }
    }

    pub fn level(&self) -> f32 {
        self.current
    }

    fn level_for(&self, register: u32) -> f32 {
        self.window.apply(dac_level(register, self.length()))
    }

    fn mask(&self) -> u32 {
        (1u32 << self.length()) - 1
    }

    /// Probability that the feedback bit is inverted.
    ///
    /// The panel is linear: the knob runs from 7pm (every bit flips) through
    /// noon (half) to 5pm (nothing flips), so the probability is `1 - lock`.
    fn flip_probability(&self) -> f32 {
        1.0 - from_u8(self.lock)
    }

    fn next_random_bits(&mut self) -> u32 {
        let mut state = self.rng;
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        self.rng = state;
        state
    }

    fn next_random(&mut self) -> f32 {
        (self.next_random_bits() & 0xFFFF) as f32 / 65535.0
    }

    /// Replaces a loop with no variation.
    ///
    /// A locked loop of all zeros (or all ones) copies itself forever, so the
    /// output would sit at one level with no way out. The module never hits
    /// this because its noise source seeds the register; our deterministic
    /// seed can, especially after shrinking the length.
    fn ensure_pattern(&mut self) {
        let mask = self.mask();
        let masked = self.register & mask;
        if masked != 0 && masked != mask {
            return;
        }
        let mut value = self.next_random_bits() & mask;
        if value == 0 || value == mask {
            value ^= 1;
        }
        self.register = value;
        self.step %= self.length();
        self.target = self.level_for(self.register);
    }

    /// Marbles-style lag: a one-pole glide blended with a phase-warped ramp.
    ///
    /// The ramp is driven by the position inside the step, so it always
    /// completes exactly at the next clock, whatever the tempo. The one-pole
    /// term gives the slower, never-quite-arriving glide at low smoothness.
    fn smooth(&mut self, delta_ms: u32, period: f32) {
        let smoothness = from_u8(self.smoothing);
        let phase = (self.elapsed_ms / period).clamp(0.0, 1.0);

        // One-pole coefficient: a fraction of the clock rate, scaled over
        // seven octaves. Near zero smoothness it is forced to unity.
        let phase_step = delta_ms as f32 / period;
        let mut frequency = phase_step * 0.25 * libm::powf(2.0, 7.0 * (1.0 - smoothness));
        if frequency >= 1.0 {
            frequency = 1.0;
        }
        if smoothness <= 0.05 {
            frequency += 20.0 * (0.05 - smoothness) * (1.0 - frequency);
        }
        self.lp_state += frequency * (self.target - self.lp_state);

        // Phase-warped ramp: raised cosine, crossfaded toward linear as
        // smoothness falls.
        let warped = 0.5 - 0.5 * libm::cosf(core::f32::consts::PI * phase);
        let linearity = ((1.0 - smoothness) * 5.0).clamp(0.0, 1.0);
        let interp_phase = warped + (phase - warped) * linearity;
        let interp = self.ramp_start + (self.target - self.ramp_start) * interp_phase;

        // High smoothness uses the ramp; low smoothness uses the glide.
        let interp_amount = ((smoothness - 0.6) * 5.0).clamp(0.0, 1.0);
        self.current = self.lp_state + (interp - self.lp_state) * interp_amount;
    }

    fn shift(&mut self) {
        // The glide starts from whatever the output was at the clock edge.
        self.ramp_start = self.current;
        let length = self.length();
        let last = (self.register >> (length - 1)) & 1;
        let invert = self.next_random() < self.flip_probability();
        let bit = if invert { 1 - last } else { last };
        self.register = ((self.register << 1) | bit) & self.mask();
        self.step = (self.step + 1) % length;
        self.target = self.level_for(self.register);
        self.steps_done += 1;
        if !self.looping && self.steps_done >= length as u32 {
            self.finished = true;
        }
    }

    #[cfg(test)]
    pub(crate) fn set_register(&mut self, register: u32) {
        self.register = register & self.mask();
        self.target = self.level_for(self.register);
    }

    /// Snaps the output to the target, bypassing smoothing.
    #[cfg(test)]
    pub(crate) fn snap(&mut self) {
        self.current = self.target;
        self.ramp_start = self.target;
        self.lp_state = self.target;
    }
}

impl Default for Turing {
    fn default() -> Self {
        Self::new()
    }
}

impl Controllable for Turing {
    fn control_slot_value(&self, control: u8) -> Option<f32> {
        Some(match TuringControl::for_slot(control)? {
            TuringControl::Span => from_u8(self.window.span),
            TuringControl::Length => {
                (self.length() - MIN_LENGTH) as f32 / (MAX_LENGTH - MIN_LENGTH) as f32
            }
            TuringControl::Lock => from_u8(self.lock),
            TuringControl::Speed => from_u8(self.rate.speed),
            TuringControl::Bottom => from_u8(self.window.bottom),
            TuringControl::Smoothing => from_u8(self.smoothing),
            TuringControl::SpeedMult => from_u8(self.rate.speed_mult),
        })
    }

    fn set_control(&mut self, control: u8, value: f32) {
        let Some(control) = TuringControl::for_slot(control) else {
            return;
        };
        let value = value.clamp(0.0, 1.0);
        match control {
            TuringControl::Span => {
                self.window.span = to_u8(value);
                self.target = self.level_for(self.register);
            }
            TuringControl::Length => {
                let span = (MAX_LENGTH - MIN_LENGTH) as f32;
                self.length_index = libm::roundf(value * span) as u8 + MIN_LENGTH - 1;
                self.register &= self.mask();
                self.step %= self.length();
                self.ensure_pattern();
                self.target = self.level_for(self.register);
            }
            TuringControl::Lock => {
                self.lock = to_u8(value);
                // Locking a loop with no variation would freeze it forever.
                self.ensure_pattern();
            }
            TuringControl::Speed => self.rate.speed = to_u8(value),
            TuringControl::Bottom => {
                self.window.bottom = to_u8(value);
                self.target = self.level_for(self.register);
            }
            TuringControl::Smoothing => self.smoothing = to_u8(value),
            TuringControl::SpeedMult => self.rate.speed_mult = to_u8(value),
        }
    }
}

impl Modulation for Turing {
    fn start(&mut self) {
        self.steps_done = 0;
        self.finished = false;
        self.step = 0;
        // Fire the first step on the next tick.
        self.elapsed_ms = self.rate.period_ms(self.clock);
        self.target = self.level_for(self.register);
        self.current = self.target;
        self.ramp_start = self.target;
        self.lp_state = self.target;
    }

    fn gate(&mut self, _open: bool) {}

    fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    fn advance(&mut self, delta_ms: u32) -> Option<f32> {
        if self.finished {
            return None;
        }
        // A stopped transport freezes a synced loop where it is.
        if self.rate.sync && !self.clock.running {
            return Some(self.current);
        }
        let period = self.rate.period_ms(self.clock).max(1.0);
        self.elapsed_ms += delta_ms as f32;
        let mut fired = 0;
        while self.elapsed_ms >= period && fired < MAX_LENGTH {
            self.elapsed_ms -= period;
            self.shift();
            fired += 1;
            if self.finished {
                break;
            }
        }

        self.smooth(delta_ms, period);
        Some(self.current)
    }

    fn apply_input(&mut self, value: f32) {
        self.lock = to_u8(value.clamp(0.0, 1.0));
    }

    fn set_clock(&mut self, clock: ClockState) {
        self.clock = clock;
    }

    fn set_sync(&mut self, on: bool) {
        self.rate.sync = on;
        if on && self.clock.running && self.clock.bpm > 0.0 {
            let step = self.rate.cycle_beats();
            let period = self.rate.period_ms(self.clock);
            if step > 0.0 && period.is_finite() {
                let position = self.clock.beats / step;
                let fraction = position - libm::floorf(position);
                self.elapsed_ms = fraction * period;
            }
        }
    }

    fn reset_clock(&mut self) {
        self.step = 0;
        self.elapsed_ms = 0.0;
        self.ramp_start = self.target;
        self.current = self.target;
        self.lp_state = self.target;
    }
}

#[cfg(test)]
mod test;
