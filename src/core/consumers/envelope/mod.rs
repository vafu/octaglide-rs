//! Envelope shape: an AD/AR/ADSR level generator driven by a lane.
//!
//! The shape knows nothing about notes, triggers, voices, or MIDI. It is
//! started and stopped by its owning [`ModLaneConsumer`](crate::core::consumers::ModLaneConsumer)
//! and reports a normalized level each tick.

pub(super) use crate::core::to_u8;
use crate::core::{Activity, Controllable, Modulation, Observable, from_u8};

pub mod calc;
pub mod params;
pub use self::params::{EnvelopeMode, EnvelopeParams, EnvelopeStageParams};

use self::calc::{Level, StageSel};

const CC_TO_MS: u32 = 16;

/// Parameters, addressed by physical control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EnvelopeControl {
    ReleaseDuration,
    Sustain,
    DecayDuration,
    AttackDuration,
    ReleaseCurve,
    DecayCurve,
    AttackCurve,
}

impl EnvelopeControl {
    /// Addresses 0..=3 are the sliders right to left (release, sustain, decay,
    /// attack); 4..=7 are the same strips with the encoder held. The alternate
    /// bank reuses release/decay/attack for their curves and leaves sustain at
    /// its level, so address 5 is the sustain alias of address 1.
    const MAP: [Option<EnvelopeControl>; crate::core::CONTROL_SLOTS] = [
        Some(EnvelopeControl::ReleaseDuration), // 0 (rightmost)
        Some(EnvelopeControl::Sustain),         // 1
        Some(EnvelopeControl::DecayDuration),   // 2
        Some(EnvelopeControl::AttackDuration),  // 3 (leftmost)
        Some(EnvelopeControl::ReleaseCurve),    // 4
        Some(EnvelopeControl::Sustain),         // 5 (sustain alias)
        Some(EnvelopeControl::DecayCurve),      // 6
        Some(EnvelopeControl::AttackCurve),     // 7
    ];

    pub(super) fn for_slot(slot: u8) -> Option<Self> {
        Self::MAP.get(slot as usize).copied().flatten()
    }
}

/// The AD/AR/ADSR shape, without any trigger policy or output addressing.
#[derive(Debug)]
pub struct Envelope {
    params: EnvelopeParams,
    /// The in-progress cycle, if the lane has started one.
    engine: Option<Engine>,
    /// Whether the gate is currently open (a note is held).
    gated: bool,
    /// The most recent level reported by `advance`, for display.
    last_level: f32,
}

/// Position of the envelope cycle currently in flight.
#[derive(Debug)]
struct Engine {
    /// Index into the mode's stage sequence.
    stage_idx: usize,
    /// Milliseconds elapsed inside the current stage.
    stage_elapsed: u32,
    /// Set once the last stage has completed; the next tick reports idle.
    finished: bool,
}

impl Envelope {
    pub fn new() -> Self {
        Self::with_mode(EnvelopeMode::Ad)
    }

    /// Creates an envelope of the given AD/AR/ADSR variant.
    pub fn with_mode(mode: EnvelopeMode) -> Self {
        Self {
            params: EnvelopeParams {
                mode,
                ..EnvelopeParams::INITIAL
            },
            engine: None,
            gated: false,
            last_level: 0.0,
        }
    }

    fn fresh() -> Engine {
        Engine {
            stage_idx: 0,
            stage_elapsed: 0,
            finished: false,
        }
    }

    fn set(&mut self, control: EnvelopeControl, value: f32) {
        let value = to_u8(value);
        match control {
            EnvelopeControl::AttackDuration => self.params.attack.duration = value,
            EnvelopeControl::DecayDuration => self.params.decay.duration = value,
            EnvelopeControl::Sustain => self.params.sustain = value,
            EnvelopeControl::ReleaseDuration => self.params.release.duration = value,
            EnvelopeControl::AttackCurve => self.params.attack.curve = value,
            EnvelopeControl::DecayCurve => self.params.decay.curve = value,
            EnvelopeControl::ReleaseCurve => self.params.release.curve = value,
        }
        self.rescale_position();
    }

    fn get(&self, control: EnvelopeControl) -> f32 {
        match control {
            EnvelopeControl::AttackDuration => from_u8(self.params.attack.duration),
            EnvelopeControl::DecayDuration => from_u8(self.params.decay.duration),
            EnvelopeControl::Sustain => from_u8(self.params.sustain),
            EnvelopeControl::ReleaseDuration => from_u8(self.params.release.duration),
            EnvelopeControl::AttackCurve => from_u8(self.params.attack.curve),
            EnvelopeControl::DecayCurve => from_u8(self.params.decay.curve),
            EnvelopeControl::ReleaseCurve => from_u8(self.params.release.curve),
        }
    }

    /// Keeps the running envelope's relative position when a stage length changes.
    fn rescale_position(&mut self) {
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let stage_count = self.sequence().len();
        let stage_idx = if engine.stage_idx >= stage_count {
            0
        } else {
            engine.stage_idx
        };
        let mut probe = Engine {
            stage_idx,
            stage_elapsed: engine.stage_elapsed,
            finished: engine.finished,
        };
        let previous_ms = self.stage_ms(&probe).max(1);
        let fraction = (probe.stage_elapsed as f32 / previous_ms as f32).clamp(0.0, 1.0);
        probe.stage_elapsed = 0;
        let new_ms = self.stage_ms(&probe);
        let elapsed = libm::roundf(fraction * new_ms as f32) as u32;

        if let Some(engine) = self.engine.as_mut() {
            engine.stage_idx = stage_idx;
            engine.stage_elapsed = elapsed;
        }
    }

    fn sequence(&self) -> calc::Mode {
        calc::sequence(self.params.mode.index())
    }

    fn stage_desc(&self, engine: &Engine) -> &'static calc::StageDesc {
        &self.sequence()[engine.stage_idx]
    }

    fn stage_params(&self, engine: &Engine) -> Option<&EnvelopeStageParams> {
        match self.stage_desc(engine).sel {
            StageSel::Attack => Some(&self.params.attack),
            StageSel::Decay => Some(&self.params.decay),
            StageSel::Release => Some(&self.params.release),
            StageSel::None => None,
        }
    }

    /// Minimum update interval implied by the current stage's slope.
    pub(crate) fn demand_interval_ms(&self, error: f32) -> u32 {
        let stage_ms = self
            .engine
            .as_ref()
            .map(|engine| self.stage_ms(engine))
            .unwrap_or_else(|| self.params.attack.duration as u32 * CC_TO_MS)
            .max(1) as f32;
        (error * stage_ms).clamp(1.0, 1000.0) as u32
    }

    fn stage_ms(&self, engine: &Engine) -> u32 {
        self.stage_params(engine)
            .map(|stage| stage.duration as u32 * CC_TO_MS)
            .unwrap_or(0)
    }

    fn is_hold(&self, engine: &Engine) -> bool {
        matches!(self.stage_desc(engine).kind, calc::StageKind::Hold)
    }

    fn sustain(&self) -> f32 {
        from_u8(self.params.sustain)
    }

    fn resolve(&self, level: Level) -> f32 {
        match level {
            Level::Zero => 0.0,
            Level::Full => 1.0,
            Level::Sustain => self.sustain(),
        }
    }

    /// Level reached at the end of the last ramp before the current hold.
    fn hold_level(&self, engine: &Engine) -> f32 {
        match self.stage_desc(engine).kind {
            calc::StageKind::Ramp { to, .. } => self.resolve(to),
            calc::StageKind::Hold => self
                .sequence()
                .iter()
                .take(engine.stage_idx)
                .rev()
                .find_map(|desc| match desc.kind {
                    calc::StageKind::Ramp { to, .. } => Some(self.resolve(to)),
                    calc::StageKind::Hold => None,
                })
                .unwrap_or(0.0),
        }
    }

    fn ramp(&self, engine: &Engine, progress: f32) -> f32 {
        let calc::StageKind::Ramp { from, to } = self.stage_desc(engine).kind else {
            return self.hold_level(engine);
        };
        let stage = self
            .stage_params(engine)
            .expect("ramp stage must have params");
        calc::envelope_level(progress, stage.curve, self.resolve(from), self.resolve(to))
    }

    fn advance_stage(&self, engine: &mut Engine) -> bool {
        engine.stage_idx += 1;
        engine.stage_elapsed = 0;
        let done = engine.stage_idx >= self.sequence().len();
        if done {
            engine.stage_idx = 0;
        }
        !done
    }
}

impl Default for Envelope {
    fn default() -> Self {
        Self::new()
    }
}

impl Controllable for Envelope {
    fn control_slot_value(&self, slot: u8) -> Option<f32> {
        EnvelopeControl::for_slot(slot).map(|control| self.get(control))
    }

    fn set_control(&mut self, slot: u8, value: f32) {
        if let Some(control) = EnvelopeControl::for_slot(slot) {
            self.set(control, value);
        }
    }
}

impl Observable for Envelope {
    fn activity(&self) -> Activity {
        let Some(engine) = self.engine.as_ref() else {
            return Activity::Idle;
        };
        // A finished cycle has effectively stopped; report idle.
        if engine.finished {
            return Activity::Idle;
        }
        let progress = if self.is_hold(engine) {
            0.0
        } else {
            let duration = self.stage_ms(engine);
            if duration == 0 {
                1.0
            } else {
                (engine.stage_elapsed as f32 / duration as f32).clamp(0.0, 1.0)
            }
        };
        Activity::Envelope {
            stage: engine.stage_idx as u8,
            progress,
            level: self.last_level.clamp(0.0, 1.0),
        }
    }
}

impl Modulation for Envelope {
    fn start(&mut self) {
        self.engine = Some(Self::fresh());
        self.last_level = 0.0;
    }

    fn gate(&mut self, open: bool) {
        self.gated = open;
    }

    fn apply_input(&mut self, value: f32) {
        self.set(EnvelopeControl::AttackDuration, value);
    }

    /// Advances the cycle and reports the current level.
    ///
    /// Returns `None` once the cycle has completed (and on the tick after).
    /// Stage transitions that land inside one tick collapse to the final level.
    fn advance(&mut self, delta_ms: u32) -> Option<f32> {
        let level = self.advance_cycle(delta_ms);
        if let Some(value) = level {
            self.last_level = value;
        }
        level
    }
}

impl Envelope {
    fn advance_cycle(&mut self, delta_ms: u32) -> Option<f32> {
        if self.engine.as_ref()?.finished {
            self.engine = None;
            return None;
        }

        let mut remaining = delta_ms;

        loop {
            let engine = self.engine.as_ref()?;

            if self.is_hold(engine) {
                let level = self.hold_level(engine);
                if self.gated {
                    return Some(level);
                }
                let mut engine = self.engine.take()?;
                let more = self.advance_stage(&mut engine);
                self.engine = Some(engine);
                if !more {
                    self.finish();
                    return Some(level);
                }
                continue;
            }

            let duration = self.stage_ms(engine);
            let elapsed = engine.stage_elapsed.saturating_add(remaining);
            if duration == 0 {
                // A zero-duration stage still needs one sample, otherwise a
                // 0-attack/0-decay envelope completes before the peak is ever
                // emitted. Advance exactly one stage per tick in this case.
                let level = self.ramp(engine, 1.0);
                let mut engine = self.engine.take()?;
                let more = self.advance_stage(&mut engine);
                self.engine = Some(engine);
                if !more {
                    self.finish();
                }
                return Some(level);
            }
            if elapsed >= duration {
                let level = self.ramp(engine, 1.0);
                remaining = elapsed.saturating_sub(duration);
                let mut engine = self.engine.take()?;
                let more = self.advance_stage(&mut engine);
                self.engine = Some(engine);
                if !more {
                    self.finish();
                    return Some(level);
                }
                continue;
            }

            let progress = elapsed as f32 / duration as f32;
            let level = self.ramp(engine, progress);
            if let Some(engine) = self.engine.as_mut() {
                engine.stage_elapsed = elapsed;
            }
            return Some(level);
        }
    }
}

impl Envelope {
    fn finish(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            engine.finished = true;
        }
    }
}
