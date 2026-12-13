//! A modulation lane: the slot occupant that owns trigger policy and timing.
//!
//! The lane is the only thing that interprets [`Trigger`]. It drives one
//! [`Modulation`] shape and emits that shape's level as a
//! `VoiceOutput::Control` on its output lane. Shapes are modes: the Main axis
//! selects which modulation (AD, AR, ADSR, LFO, Passthrough); the Secondary
//! axis selects the trigger policy.
//!
//! Each lane also claims its MIDI CC. When that CC arrives the lane stores the
//! value and applies it through the current shape's strategy; switching shapes
//! re-applies the stored value. The Passthrough shape re-emits the value on the
//! lane's output instead.

use crate::core::{
    Activity, ClockState, Controllable, Input, ModeAxis, Modulation, Observable, OutputEvents,
    Switchable, Timed, Trigger, VoiceId, VoiceOutput,
};

use super::Mutator;
use super::envelope::{Envelope, EnvelopeMode};
use super::lfo::Lfo;
use super::passthrough::Passthrough;
use super::turing::{Turing, TuringState};

/// Shape selected by the lane's Main axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneMode {
    Ad,
    Ar,
    Adsr,
    Lfo,
    Passthrough,
    Turing,
}

impl LaneMode {
    pub const COUNT: u8 = 6;

    pub const fn index(self) -> u8 {
        match self {
            Self::Ad => 0,
            Self::Ar => 1,
            Self::Adsr => 2,
            Self::Lfo => 3,
            Self::Passthrough => 4,
            Self::Turing => 5,
        }
    }

    pub const fn from_index(index: u8) -> Self {
        match index {
            1 => Self::Ar,
            2 => Self::Adsr,
            3 => Self::Lfo,
            4 => Self::Passthrough,
            5 => Self::Turing,
            _ => Self::Ad,
        }
    }
}

/// One step of the 14-bit wire resolution; smaller changes are not sent.
const MIN_EMIT_STEP: f32 = 1.0 / 16384.0;

/// The shape each lane starts in: MOD1/MOD2 are free-running LFOs, MOD3/MOD4
/// are note-triggered AD envelopes. This is the single lane-to-shape mapping.
const DEFAULT_MODE: [LaneMode; 4] = [LaneMode::Lfo, LaneMode::Lfo, LaneMode::Ad, LaneMode::Ad];
/// The shapes the lane can drive. Each is a distinct modulation (mode).
#[derive(Debug)]
enum Shape {
    Ad(Envelope),
    Ar(Envelope),
    Adsr(Envelope),
    Lfo(Lfo),
    Passthrough(Passthrough),
    Turing(Turing),
}

impl Shape {
    fn demand_interval_ms(&self, error: f32) -> u32 {
        match self {
            Shape::Ad(e) | Shape::Ar(e) | Shape::Adsr(e) => e.demand_interval_ms(error),
            Shape::Lfo(l) => l.demand_interval_ms(error),
            Shape::Turing(t) => t.demand_interval_ms(),
            Shape::Passthrough(_) => crate::core::emission::INPUT_DRIVEN_INTERVAL_MS,
        }
    }

    fn new(mode: LaneMode) -> Self {
        match mode {
            LaneMode::Ad => Shape::Ad(Envelope::with_mode(EnvelopeMode::Ad)),
            LaneMode::Ar => Shape::Ar(Envelope::with_mode(EnvelopeMode::Ar)),
            LaneMode::Adsr => Shape::Adsr(Envelope::with_mode(EnvelopeMode::Adsr)),
            LaneMode::Lfo => Shape::Lfo(Lfo::new()),
            LaneMode::Passthrough => Shape::Passthrough(Passthrough),
            LaneMode::Turing => Shape::Turing(Turing::new()),
        }
    }

    fn is_passthrough(&self) -> bool {
        matches!(self, Shape::Passthrough(_))
    }

    fn modulation_mut(&mut self) -> &mut dyn Modulation {
        match self {
            Shape::Ad(e) | Shape::Ar(e) | Shape::Adsr(e) => e,
            Shape::Lfo(l) => l,
            Shape::Passthrough(p) => p,
            Shape::Turing(t) => t,
        }
    }

    fn activity(&self) -> Activity {
        match self {
            Shape::Ad(e) | Shape::Ar(e) | Shape::Adsr(e) => e.activity(),
            Shape::Lfo(l) => l.activity(),
            Shape::Passthrough(_) => Activity::Idle,
            Shape::Turing(_) => Activity::Idle,
        }
    }

    fn level(&self) -> Option<f32> {
        match self {
            Shape::Ad(e) | Shape::Ar(e) | Shape::Adsr(e) => match e.activity() {
                Activity::Envelope { level, .. } => Some(level),
                _ => None,
            },
            Shape::Lfo(l) => Some(l.level()),
            Shape::Passthrough(_) => None,
            Shape::Turing(t) => Some(t.level()),
        }
    }
}

/// Owns the shapes plus the trigger policy and timing that drive them.
#[derive(Debug)]
pub struct ModLaneConsumer {
    voice: VoiceId,
    lane: u8,
    trigger: Trigger,
    shape: Shape,
    /// Shape selected on the Main axis.
    mode: LaneMode,
    running: bool,
    gate_open: bool,
    /// The lane CC this consumer claims.
    pub input_cc: u8,
    /// The last value received on `input_cc`, kept for shape recall.
    pub last_input: Option<f32>,
    /// Whether this lane is bipolar, which selects 14-bit output.
    bipolar: bool,
    /// Last level emitted on the wire, for change detection.
    last_emitted: Option<f32>,
    /// Milliseconds since the last emission, for rate limiting.
    /// Toggle 0: synchronise the rate to the transport.
    sync: bool,
}

impl ModLaneConsumer {
    /// Builds a fresh lane in the shape and trigger it starts with.
    ///
    /// The lane knows its own per-index defaults, so callers (e.g. the
    /// `Kind -> SlotConsumer` bridge) never repeat this mapping.
    pub fn new(voice: VoiceId, lane: u8) -> Self {
        let mode = DEFAULT_MODE[lane as usize % DEFAULT_MODE.len()];
        let trigger = if mode == LaneMode::Lfo {
            Trigger::FREE_LOOP
        } else {
            Trigger::NOTE_ONCE
        };
        Self::with_mode(voice, lane, mode, trigger)
    }

    /// Builds a note-triggered AD envelope lane.
    #[cfg(test)]
    pub fn envelope(voice: VoiceId, lane: u8) -> Self {
        Self::with_mode(voice, lane, LaneMode::Ad, Trigger::NOTE_ONCE)
    }

    /// Builds a free-running LFO lane.
    #[cfg(test)]
    pub fn lfo(voice: VoiceId, lane: u8) -> Self {
        Self::with_mode(voice, lane, LaneMode::Lfo, Trigger::FREE_LOOP)
    }

    fn with_mode(voice: VoiceId, lane: u8, mode: LaneMode, trigger: Trigger) -> Self {
        let mut consumer = Self {
            voice,
            lane,
            trigger,
            shape: Shape::new(mode),
            mode,
            running: false,
            gate_open: false,
            input_cc: Self::owned_ccs_for(lane)[0],
            last_input: None,
            bipolar: matches!(mode, LaneMode::Lfo | LaneMode::Turing),
            last_emitted: None,
            sync: false,
        };
        if !trigger.note_triggered() {
            consumer.begin();
        }
        consumer
    }

    /// Wire resolution for this lane: bipolar modulation is 14-bit.
    fn resolution(&self) -> crate::core::Resolution {
        if self.bipolar {
            crate::core::Resolution::HighRes
        } else {
            crate::core::Resolution::SevenBit
        }
    }

    /// Predicted wire demand for this lane at the current shape settings.
    pub fn demand(&self) -> crate::core::LaneDemand {
        let resolution = self.resolution();
        let priority = match self.mode {
            LaneMode::Ad | LaneMode::Ar | LaneMode::Adsr => 3,
            LaneMode::Passthrough => 2,
            LaneMode::Lfo | LaneMode::Turing => 1,
        };
        crate::core::LaneDemand {
            voice: self.voice,
            lane: self.lane,
            priority,
            interval_ms: self.shape.demand_interval_ms(resolution.error()),
            resolution,
            value: self.last_emitted.unwrap_or(0.0),
        }
    }

    /// This lane's index, matching its [`crate::core::Kind::ModLane`].
    pub const fn lane(&self) -> u8 {
        self.lane
    }

    /// The level this lane is currently emitting, if it is running.
    ///
    /// Free-running shapes report their live level; a passthrough lane reports
    /// the last CC it re-emitted.
    pub fn output_level(&self) -> Option<f32> {
        if self.shape.is_passthrough() {
            return self.last_input;
        }
        if !self.running {
            return None;
        }
        self.shape.level()
    }

    pub(crate) fn set_clock(&mut self, clock: ClockState) {
        self.shape_mut().set_clock(clock);
    }

    pub(crate) fn reset_clock(&mut self) {
        self.shape_mut().reset_clock();
    }

    /// Live Turing buffer, when this lane's shape is a Turing machine.
    pub(crate) fn turing_state(&self) -> Option<TuringState> {
        match &self.shape {
            Shape::Turing(turing) => Some(turing.state()),
            _ => None,
        }
    }

    /// The CCs a lane with this index claims (always exactly one).
    pub const fn owned_ccs_for(lane: u8) -> &'static [u8] {
        crate::core::routing::LANE_CC_SLICES
            [lane as usize % crate::core::routing::LANE_CC_SLICES.len()]
    }

    fn shape_mut(&mut self) -> &mut dyn Modulation {
        self.shape.modulation_mut()
    }

    fn begin(&mut self) {
        let loops = self.trigger.loops();
        self.shape_mut().set_looping(loops);
        self.shape_mut().start();
        self.running = true;
    }

    fn select_shape(&mut self, index: u8, out: &mut OutputEvents) {
        let mode = LaneMode::from_index(index);
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        self.shape = Shape::new(mode);
        let loops = self.trigger.loops();
        self.shape_mut().set_looping(loops);
        // The trigger policy is independent of the shape type: a free-running
        // trigger starts immediately, a note-triggered one waits for a note
        // (or resumes if one is already held).
        if !self.trigger.note_triggered() || self.gate_open {
            self.begin();
        } else {
            self.running = false;
        }
        if let Some(value) = self.last_input {
            self.apply_input(value, out);
        }
    }

    /// Routes a lane CC value through the current shape.
    ///
    /// Non-passthrough shapes consume it as a parameter; passthrough re-emits
    /// it on the lane's output.
    fn apply_input(&mut self, value: f32, out: &mut OutputEvents) {
        if self.shape.is_passthrough() {
            out.push(VoiceOutput::Control {
                voice: self.voice,
                lane: self.lane,
                value: value.clamp(0.0, 1.0),
                resolution: self.resolution(),
            })
            .ok();
        } else {
            self.shape_mut().apply_input(value);
        }
    }

    fn gate(&mut self, open: bool) {
        self.gate_open = open;
        self.shape_mut().gate(open);
        if open && self.trigger.note_triggered() {
            self.begin();
        }
    }
}

impl Mutator for ModLaneConsumer {
    const ACCEPTS_NOTES: bool = true;

    fn mutate(&mut self, input: &mut Input, out: &mut OutputEvents) {
        match input {
            Input::Note(transition) => {
                // Lanes derive gate edges from the note transition.
                match transition.kind {
                    crate::core::NoteKind::Press => self.gate(true),
                    crate::core::NoteKind::Release if !transition.any_held => self.gate(false),
                    crate::core::NoteKind::Release => {}
                }
            }
            Input::ControlUpdate { control, value, .. } => {
                if self.shape_mut().control_slot_value(*control).is_some() {
                    self.shape_mut().set_control(*control, *value);
                }
            }
            Input::Control { cc, value, .. } if *cc == self.input_cc => {
                let value = value.clamp(0.0, 1.0);
                self.last_input = Some(value);
                self.apply_input(value, out);
            }
            Input::ModeSet { axis, index, .. } => match axis {
                ModeAxis::Main => self.select_shape(*index, out),
                ModeAxis::Secondary => self.set_mode(*axis, *index),
            },
            _ => {}
        }
    }
}

impl Timed for ModLaneConsumer {
    fn advance(&mut self, delta_ms: u32) -> Option<OutputEvents> {
        if !self.running {
            return None;
        }
        let level = match self.shape_mut().advance(delta_ms) {
            Some(level) => level,
            None => {
                if self.trigger.loops() {
                    self.begin();
                } else {
                    self.running = false;
                    // A finished shape is at its terminal level (zero for an
                    // envelope). Bypass the rate gate so the receiving CV
                    // actually closes; otherwise the last update is lost.
                    if let Some(last) = self.last_emitted
                        && last > MIN_EMIT_STEP
                    {
                        self.last_emitted = Some(0.0);
                        let mut out = OutputEvents::new();
                        if out
                            .push(VoiceOutput::Control {
                                voice: self.voice,
                                lane: self.lane,
                                value: 0.0,
                                resolution: self.resolution(),
                            })
                            .is_err()
                        {
                            log::warn!("lane output overflow (final)");
                        }
                        return Some(out);
                    }
                }
                return None;
            }
        };

        let changed = self
            .last_emitted
            .is_none_or(|last| (last - level).abs() >= MIN_EMIT_STEP);
        if !changed {
            return None;
        }
        self.last_emitted = Some(level);

        let mut out = OutputEvents::new();
        if out
            .push(VoiceOutput::Control {
                voice: self.voice,
                lane: self.lane,
                value: level,
                resolution: self.resolution(),
            })
            .is_err()
        {
            log::warn!("lane output overflow");
        }
        Some(out)
    }
}

impl Observable for ModLaneConsumer {
    fn activity(&self) -> Activity {
        if self.shape.is_passthrough() || !self.running {
            return Activity::Idle;
        }
        self.shape.activity()
    }
}

impl Controllable for ModLaneConsumer {
    fn toggle(&self, index: u8) -> bool {
        match index {
            0 => self.sync,
            1 => self.bipolar,
            _ => false,
        }
    }

    fn set_toggle(&mut self, index: u8, on: bool) {
        match index {
            0 => {
                self.sync = on;
                self.shape_mut().set_sync(on);
            }
            1 => self.bipolar = on,
            _ => {}
        }
    }

    fn control_slot_value(&self, slot: u8) -> Option<f32> {
        match &self.shape {
            Shape::Ad(e) | Shape::Ar(e) | Shape::Adsr(e) => e.control_slot_value(slot),
            Shape::Lfo(l) => l.control_slot_value(slot),
            Shape::Passthrough(p) => p.control_slot_value(slot),
            Shape::Turing(t) => t.control_slot_value(slot),
        }
    }

    fn set_control(&mut self, slot: u8, value: f32) {
        self.shape_mut().set_control(slot, value);
    }
}

impl Switchable for ModLaneConsumer {
    fn mode_count(&self, axis: ModeAxis) -> u8 {
        match axis {
            ModeAxis::Main => LaneMode::COUNT,
            ModeAxis::Secondary => Trigger::COUNT,
        }
    }

    fn mode_index(&self, axis: ModeAxis) -> u8 {
        match axis {
            ModeAxis::Main => self.mode.index(),
            ModeAxis::Secondary => self.trigger.index(),
        }
    }

    fn set_mode(&mut self, axis: ModeAxis, index: u8) {
        match axis {
            // Shape switches recall the last input CC, so the UI path (which
            // has no `out`) cannot emit passthrough; runtime shape changes go
            // through `Mutator::mutate` via `ModeSet`.
            ModeAxis::Main => self.select_shape(index, &mut OutputEvents::new()),
            ModeAxis::Secondary => {
                let trigger = Trigger::from_index(index);
                self.trigger = trigger;
                self.shape_mut().set_looping(trigger.loops());
                if !trigger.note_triggered() && !self.running {
                    self.begin();
                }
            }
        }
    }
}
