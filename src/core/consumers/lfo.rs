//! LFO shape: a free-running bipolar oscillator.
//!
//! The shape is bipolar around the mid rail:
//! `level = clamp(0.5 + depth*wave + offset, 0, 1)`. Depth scales amplitude
//! up to ±0.5, and the function offset shifts the whole wave vertically
//! (rectified by the clamp).

use crate::core::{Activity, ClockState, Controllable, Modulation, Observable, from_u8, to_u8};

use super::rate::Rate;

/// Parameters, addressed by physical control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoControl {
    Speed,
    Shape,
    Depth,
    SpeedMult,
    Phase,
    Offset,
}

impl LfoControl {
    /// Addresses 0..=3 are the sliders right to left; 4..=7 are the same
    /// strips with the encoder held. Addresses 1 and 5 are reserved.
    const MAP: [Option<LfoControl>; crate::core::CONTROL_SLOTS] = [
        Some(LfoControl::Depth),     // 0 (rightmost)
        None,                        // 1 (reserved)
        Some(LfoControl::Shape),     // 2
        Some(LfoControl::Speed),     // 3 (leftmost)
        Some(LfoControl::Offset),    // 4
        None,                        // 5 (reserved)
        Some(LfoControl::Phase),     // 6
        Some(LfoControl::SpeedMult), // 7
    ];

    fn for_slot(slot: u8) -> Option<Self> {
        Self::MAP.get(slot as usize).copied().flatten()
    }
}

/// Number of base waveforms in the shape table. The Shape slider morphs
/// continuously between adjacent entries.
pub const SHAPE_COUNT: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LfoParams {
    pub speed: u8,
    pub shape: u8,
    pub depth: u8,
    pub speed_mult: u8,
    pub phase: u8,
    pub offset: u8,
}

impl LfoParams {
    pub const INITIAL: Self = Self {
        speed: 48,
        shape: 0,
        depth: 127,
        speed_mult: 0,
        phase: 0,
        offset: 64,
    };

    fn rate(&self) -> Rate {
        Rate {
            speed: self.speed,
            speed_mult: self.speed_mult,
            sync: false,
        }
    }

    /// Minimum update interval implied by the LFO's maximum slope.
    pub(crate) fn demand_interval_ms(&self, error: f32) -> u32 {
        let rate = self.rate_hz().max(0.001);
        let amplitude = from_u8(self.depth) * 0.5;
        let slope_per_ms = 2.0 * core::f32::consts::PI * rate * amplitude / 1000.0;
        if slope_per_ms <= 0.0 {
            return 1000;
        }
        (error / slope_per_ms).clamp(1.0, 1000.0) as u32
    }

    pub fn rate_hz(&self) -> f32 {
        self.rate().hz()
    }

    /// Continuous position across the shape table: 0..=(SHAPE_COUNT-1).
    ///
    /// The Shape slider morphs between adjacent base waves, so 0 is pure sine,
    /// ~1.33 is sine/triangle blend, 2 is saw, 3 is square, etc.
    pub fn shape_position(&self) -> f32 {
        from_u8(self.shape) * (SHAPE_COUNT - 1) as f32
    }

    /// Bipolar amplitude in 0.0..=0.5.
    pub fn amplitude(&self) -> f32 {
        from_u8(self.depth) * 0.5
    }

    pub fn phase_offset(&self) -> f32 {
        from_u8(self.phase)
    }

    /// Vertical offset in -0.5..=0.5 (mid at 64).
    pub fn function_offset(&self) -> f32 {
        (self.offset as f32 - 64.0) / 127.0
    }

    /// The bipolar waveform value in -1.0..=1.0 at `phase` (any real).
    pub fn wave(&self, phase: f32) -> f32 {
        morph_wave(self.shape_position(), phase)
    }

    /// Applies a physical control address, if this shape declares it.
    pub fn apply_control(&mut self, slot: u8, value: f32) {
        let Some(control) = LfoControl::for_slot(slot) else {
            return;
        };
        let value = to_u8(value);
        match control {
            LfoControl::Speed => self.speed = value,
            LfoControl::Shape => self.shape = value,
            LfoControl::Depth => self.depth = value,
            LfoControl::SpeedMult => self.speed_mult = value,
            LfoControl::Phase => self.phase = value,
            LfoControl::Offset => self.offset = value,
        }
    }

    /// The output level in 0.0..=1.0, clamped (rectified) at the rails.
    pub fn level(&self, phase: f32) -> f32 {
        let shaped = self.amplitude() * self.wave(phase + self.phase_offset());
        (0.5 + shaped + self.function_offset()).clamp(0.0, 1.0)
    }
}

/// One cycle of a waveform in -1.0..=1.0.
pub fn wave(shape: u8, phase: f32) -> f32 {
    let p = phase - libm::floorf(phase);
    match shape {
        // Triangle: -1 at 0, +1 at 0.5.
        1 => 1.0 - 4.0 * (p - 0.5).abs(),
        // Saw: -1 at 0 rising to +1 at 1.
        2 => 2.0 * p - 1.0,
        // Square: low then high.
        3 => {
            if p < 0.5 {
                -1.0
            } else {
                1.0
            }
        }
        // Sine.
        _ => libm::sinf(core::f32::consts::TAU * p),
    }
}

/// The bipolar waveform at a continuous table position, crossfading the two
/// adjacent base waves (`pos` in 0..=(SHAPE_COUNT-1)).
pub fn morph_wave(pos: f32, phase: f32) -> f32 {
    let max = (SHAPE_COUNT - 1) as f32;
    let pos = pos.clamp(0.0, max);
    let lo = libm::floorf(pos) as u8;
    let frac = pos - lo as f32;
    let a = wave(lo, phase);
    if frac <= f32::EPSILON {
        return a;
    }
    let hi = (lo + 1).min(SHAPE_COUNT - 1);
    let b = wave(hi, phase);
    a + (b - a) * frac
}

#[derive(Debug)]
pub struct Lfo {
    params: LfoParams,
    phase: f32,
    looping: bool,
    clock: ClockState,
    sync: bool,
}

impl Lfo {
    /// Minimum update interval implied by the LFO's maximum slope.
    pub(crate) fn demand_interval_ms(&self, error: f32) -> u32 {
        self.params.demand_interval_ms(error)
    }

    pub fn new() -> Self {
        Self {
            params: LfoParams::INITIAL,
            phase: 0.0,
            looping: true,
            clock: ClockState::UNKNOWN,
            sync: false,
        }
    }

    /// Current output level for the live phase, `0.0..=1.0`.
    pub fn level(&self) -> f32 {
        self.params.level(self.phase)
    }

    fn set(&mut self, control: LfoControl, value: f32) {
        let value = to_u8(value);
        match control {
            LfoControl::Speed => self.params.speed = value,
            LfoControl::Shape => self.params.shape = value,
            LfoControl::Depth => self.params.depth = value,
            LfoControl::SpeedMult => self.params.speed_mult = value,
            LfoControl::Phase => self.params.phase = value,
            LfoControl::Offset => self.params.offset = value,
        }
    }

    fn get(&self, control: LfoControl) -> f32 {
        let value = match control {
            LfoControl::Speed => self.params.speed,
            LfoControl::Shape => self.params.shape,
            LfoControl::Depth => self.params.depth,
            LfoControl::SpeedMult => self.params.speed_mult,
            LfoControl::Phase => self.params.phase,
            LfoControl::Offset => self.params.offset,
        };
        from_u8(value)
    }
}

impl Observable for Lfo {
    fn activity(&self) -> Activity {
        Activity::Lfo {
            phase: self.phase - libm::floorf(self.phase),
        }
    }
}

impl Default for Lfo {
    fn default() -> Self {
        Self::new()
    }
}

impl Controllable for Lfo {
    fn control_slot_value(&self, slot: u8) -> Option<f32> {
        LfoControl::for_slot(slot).map(|control| self.get(control))
    }

    fn set_control(&mut self, slot: u8, value: f32) {
        if let Some(control) = LfoControl::for_slot(slot) {
            self.set(control, value);
        }
    }
}

impl Modulation for Lfo {
    fn start(&mut self) {
        // The engine always runs 0..1 per cycle. The Phase control is a wave
        // offset applied inside `level`, not a head start on the engine.
        self.phase = 0.0;
    }

    fn gate(&mut self, _open: bool) {
        // The LFO ignores the gate; it free-runs once started.
    }

    fn apply_input(&mut self, value: f32) {
        self.set(LfoControl::Depth, value);
    }

    fn set_clock(&mut self, clock: ClockState) {
        self.clock = clock;
    }

    fn set_sync(&mut self, on: bool) {
        self.sync = on;
        if on && self.clock.running && self.clock.bpm > 0.0 {
            let rate = self.params.rate();
            let cycle = Rate { sync: true, ..rate }.cycle_beats();
            if cycle > 0.0 {
                let position = self.clock.beats / cycle;
                self.phase = position - libm::floorf(position);
            }
        }
    }

    fn reset_clock(&mut self) {
        self.phase = 0.0;
    }

    fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    fn advance(&mut self, delta_ms: u32) -> Option<f32> {
        if self.clock.running || !self.sync {
            let rate = self.params.rate();
            let sync = self.sync;
            let rate = Rate {
                sync,
                ..rate
            };
            let seconds = delta_ms as f32 / 1000.0;
            self.phase += rate.cycles_per_second(self.clock) * seconds;
        }
        if self.phase >= 1.0 {
            if !self.looping {
                // A one-shot trigger runs a single cycle, then reports done.
                return None;
            }
            self.phase -= libm::floorf(self.phase);
        }
        Some(self.params.level(self.phase))
    }
}

/// Samples the LFO preview at horizontal pixel `x` over one cycle.
pub fn preview_level(params: &LfoParams, x: u32) -> f32 {
    let phase = x.min(127) as f32 / 127.0;
    params.level(phase)
}

#[cfg(test)]
mod tests {
    #[test]
    fn enabling_sync_snaps_the_phase_to_the_beat_grid() {
        let quarter = (0..128u8)
            .find(|speed| crate::core::division_for(*speed).label == "1/4")
            .expect("1/4 division is reachable");
        let mut lfo = super::Lfo::new();
        lfo.set_control(3, quarter as f32 / 127.0);
        lfo.set_control(7, 0.0);
        lfo.advance(10);
        lfo.set_clock(crate::core::ClockState {
            bpm: 120.0,
            running: true,
            beats: 0.3,
        });
        lfo.set_sync(true);
        assert!((lfo.phase - 0.3).abs() < 1e-3, "phase was {}", lfo.phase);
    }

    use super::*;

    #[test]
    fn sine_centered_at_mid_with_zero_offset() {
        let mut params = LfoParams::INITIAL;
        params.depth = 127;
        params.offset = 64;
        // Phase 0 -> sine 0 -> mid; phase 0.25 -> +1 -> near full.
        assert!((params.level(0.0) - 0.5).abs() < 1e-3);
        assert!(params.level(0.25) > 0.95);
        assert!(params.level(0.75) < 0.05);
    }

    #[test]
    fn depth_scales_amplitude() {
        let mut params = LfoParams::INITIAL;
        params.offset = 64;
        params.depth = 0;
        assert!(
            (params.level(0.25) - 0.5).abs() < 1e-3,
            "zero depth is flat"
        );
        params.depth = 127;
        assert!(params.level(0.25) > 0.95, "full depth reaches the rail");
    }

    #[test]
    fn offset_raises_and_clamps() {
        let mut params = LfoParams::INITIAL;
        params.depth = 127;
        params.offset = 127; // +0.5
        // At the trough (phase 0.75) mid + (-0.5) + 0.5 = 0.5, and the peak clamps at 1.
        assert!(params.level(0.25) <= 1.0);
        assert!(params.level(0.25) >= 0.99, "peak clamps at full");
        params.offset = 0; // -0.5
        assert!(params.level(0.75) <= 0.01, "trough clamps at zero");
    }

    #[test]
    fn shapes_span_minus_one_to_one() {
        for shape in 0..SHAPE_COUNT {
            let mut min = f32::MAX;
            let mut max = f32::MIN;
            for i in 0..100 {
                let v = wave(shape, i as f32 / 100.0);
                min = min.min(v);
                max = max.max(v);
            }
            assert!(
                min >= -1.0 - 1e-3 && max <= 1.0 + 1e-3,
                "shape {shape} in range"
            );
            assert!(max - min > 1.5, "shape {shape} spans the range");
        }
    }

    #[test]
    fn rate_multiplier_is_exponential() {
        let mut params = LfoParams::INITIAL;
        params.speed_mult = 0;
        let slow = params.rate_hz();
        params.speed_mult = 127;
        let fast = params.rate_hz();
        assert!((fast / slow - 32.0).abs() < 0.5, "max multiplier is 32x");
    }

    #[test]
    fn one_shot_starts_at_cycle_zero_regardless_of_phase_offset() {
        let mut lfo = Lfo::new();
        lfo.params.phase = 127; // Phase control at maximum.
        lfo.set_looping(false);
        lfo.start();
        assert_eq!(lfo.phase, 0.0, "phase offset must not advance the engine");
        assert_eq!(lfo.level(), lfo.params.level(0.0));
        assert!(
            lfo.advance(100).is_some(),
            "one-shot must run a full cycle, not end at the offset"
        );
    }
}

#[cfg(test)]
mod morph_tests {
    use super::*;

    #[test]
    fn integer_positions_match_base_waves() {
        for shape in 0..SHAPE_COUNT {
            for i in 0..64 {
                let phase = i as f32 / 64.0;
                let morphed = morph_wave(shape as f32, phase);
                let base = wave(shape, phase);
                assert!((morphed - base).abs() < 1e-4, "shape {shape} at {phase}");
            }
        }
    }

    #[test]
    fn morphing_is_between_neighbours() {
        // At pos 0.5, every sample lies between the sine and triangle values.
        for i in 0..64 {
            let phase = i as f32 / 64.0;
            let s = wave(0, phase);
            let t = wave(1, phase);
            let m = morph_wave(0.5, phase);
            let lo = s.min(t) - 1e-4;
            let hi = s.max(t) + 1e-4;
            assert!(m >= lo && m <= hi, "phase {phase}: {m} not in [{lo},{hi}]");
        }
    }

    #[test]
    fn shape_slider_spans_the_table() {
        let mut params = LfoParams::INITIAL;
        params.shape = 0;
        assert!((params.shape_position() - 0.0).abs() < 1e-4);
        params.shape = 127;
        assert!(((params.shape_position()) - (SHAPE_COUNT - 1) as f32).abs() < 1e-3);
    }
}
