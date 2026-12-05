//! A modulation lane: the slot occupant that owns trigger policy and timing.
//!
//! The lane is the only thing that interprets [`Trigger`]. It drives one
//! [`Modulation`] shape and emits that shape's level as a
//! `VoiceOutput::Control` on its output slot. Shapes are modes: the Main axis
//! selects which modulation (AD, AR, ADSR, LFO); the Secondary axis selects the
//! trigger policy.

use crate::core::{
    Controllable, Consumer, Input, ModeAxis, Modulation, OutputEvents, Routing, Switchable,
    Timed, Trigger, VoiceId, VoiceOutput,
};

use super::envelope::{Envelope, EnvelopeMode};
use super::lfo::Lfo;

/// Main-axis count: AD, AR, ADSR, LFO.
const SHAPE_COUNT: u8 = 4;
/// Main-axis index of the LFO.
const LFO_MODE: u8 = 3;

/// The shapes the lane can drive. Each is a distinct modulation (mode).
#[derive(Debug)]
enum Shape {
    Ad(Envelope),
    Ar(Envelope),
    Adsr(Envelope),
    Lfo(Lfo),
}

impl Shape {
    fn new(index: u8) -> Self {
        match index {
            LFO_MODE => Shape::Lfo(Lfo::new()),
            1 => Shape::Ar(Envelope::with_mode(EnvelopeMode::Ar)),
            2 => Shape::Adsr(Envelope::with_mode(EnvelopeMode::Adsr)),
            _ => Shape::Ad(Envelope::with_mode(EnvelopeMode::Ad)),
        }
    }

    fn is_lfo(&self) -> bool {
        matches!(self, Shape::Lfo(_))
    }

    fn modulation_mut(&mut self) -> &mut dyn Modulation {
        match self {
            Shape::Ad(e) | Shape::Ar(e) | Shape::Adsr(e) => e,
            Shape::Lfo(l) => l,
        }
    }
}

/// Owns the shapes plus the trigger policy and timing that drive them.
#[derive(Debug)]
pub struct ModLaneConsumer {
    voice: VoiceId,
    output_slot: u8,
    trigger: Trigger,
    shape: Shape,
    /// Main-axis index: 0=AD, 1=AR, 2=ADSR, 3=LFO.
    mode: u8,
    running: bool,
    gate_open: bool,
}

impl ModLaneConsumer {
    pub fn envelope(voice: VoiceId, output_slot: u8) -> Self {
        Self {
            voice,
            output_slot,
            trigger: Trigger::NOTE_ONCE,
            shape: Shape::Ad(Envelope::new()),
            mode: 0,
            running: false,
            gate_open: false,
        }
    }

    /// Creates a lane already switched to the LFO shape, free-running.
    pub fn lfo(voice: VoiceId, output_slot: u8) -> Self {
        let mut lane = Self {
            voice,
            output_slot,
            trigger: Trigger::FREE_LOOP,
            shape: Shape::Lfo(Lfo::new()),
            mode: LFO_MODE,
            running: false,
            gate_open: false,
        };
        lane.begin();
        lane
    }

    fn is_lfo(&self) -> bool {
        self.shape.is_lfo()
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

    fn select_shape(&mut self, index: u8) {
        if index == self.mode {
            return;
        }
        self.mode = index;
        self.shape = Shape::new(index);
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
    }
}

impl Consumer for ModLaneConsumer {
    fn consume(&mut self, input: &Input, _out: &mut OutputEvents) -> Routing {
        match *input {
            Input::ControlUpdate { control, value, .. } => {
                if self.shape_mut().control_slot_value(control).is_some() {
                    self.shape_mut().set_control(control, value);
                    Routing::Consumed
                } else {
                    Routing::Forward
                }
            }
            Input::ModeSet { axis, index, .. } => {
                self.set_mode(axis, index);
                Routing::Consumed
            }
            _ => Routing::Forward,
        }
    }

    fn note_role(&self) -> crate::core::NoteRole {
        crate::core::NoteRole::Gate
    }

    fn gate(&mut self, gate: crate::core::Gate) {
        match gate {
            crate::core::Gate::Start => {
                self.gate_open = true;
                self.shape_mut().gate(true);
                if self.trigger.note_triggered() {
                    self.begin();
                }
            }
            crate::core::Gate::Stop => {
                self.gate_open = false;
                self.shape_mut().gate(false);
            }
        }
    }
}

impl Timed for ModLaneConsumer {
    fn advance(&mut self, delta_ms: u32) -> Option<OutputEvents> {
        if !self.running {
            return None;
        }
        match self.shape_mut().advance(delta_ms) {
            Some(level) => {
                let mut out = OutputEvents::new();
                out.push(VoiceOutput::Control {
                    voice: self.voice,
                    slot: self.output_slot,
                    value: level,
                })
                .ok();
                Some(out)
            }
            None => {
                if self.trigger.loops() {
                    self.begin();
                } else {
                    self.running = false;
                }
                None
            }
        }
    }
}

impl Controllable for ModLaneConsumer {
    fn control_slot_value(&self, slot: u8) -> Option<f32> {
        match &self.shape {
            Shape::Ad(e) | Shape::Ar(e) | Shape::Adsr(e) => e.control_slot_value(slot),
            Shape::Lfo(l) => l.control_slot_value(slot),
        }
    }

    fn set_control(&mut self, slot: u8, value: f32) {
        self.shape_mut().set_control(slot, value);
    }
}

impl Switchable for ModLaneConsumer {
    fn mode_count(&self, axis: ModeAxis) -> u8 {
        match axis {
            ModeAxis::Main => SHAPE_COUNT,
            ModeAxis::Secondary => Trigger::COUNT,
        }
    }

    fn mode_index(&self, axis: ModeAxis) -> u8 {
        match axis {
            ModeAxis::Main => self.mode,
            ModeAxis::Secondary => self.trigger.index(),
        }
    }

    fn set_mode(&mut self, axis: ModeAxis, index: u8) {
        match axis {
            ModeAxis::Main => self.select_shape(index),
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
