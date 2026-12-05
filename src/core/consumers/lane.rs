//! A modulation lane: the slot occupant that owns trigger policy and timing.
//!
//! The lane is the only thing that interprets [`Trigger`]; it drives one
//! [`Modulation`] shape (an envelope today) and emits that shape's level as a
//! `VoiceOutput::Control` on its output slot.

use enum_dispatch::enum_dispatch;

use crate::core::{
    Controllable, Consumer, Input, Modulation, OutputEvents, Routing, Timed, Trigger, VoiceId,
    VoiceOutput,
};

use super::envelope::Envelope;

/// Control slot reserved for the lane's trigger policy.
const TRIGGER_SLOT: u8 = 7;

/// The pluggable shapes a lane can drive.
#[enum_dispatch(Modulation, Controllable)]
#[derive(Debug)]
pub enum ModulationKind {
    Envelope(Envelope),
}

/// Owns a shape plus the trigger policy and timing that drive it.
#[derive(Debug)]
pub struct ModLaneConsumer {
    voice: VoiceId,
    output_slot: u8,
    trigger: Trigger,
    shape: ModulationKind,
    running: bool,
    gate_open: bool,
}

impl ModLaneConsumer {
    pub fn envelope(voice: VoiceId, output_slot: u8) -> Self {
        Self::new(voice, output_slot, ModulationKind::Envelope(Envelope::new()))
    }

    fn new(voice: VoiceId, output_slot: u8, shape: ModulationKind) -> Self {
        let trigger = Trigger::NOTE_ONCE;
        let mut lane = Self {
            voice,
            output_slot,
            trigger,
            shape,
            running: false,
            gate_open: false,
        };
        if !trigger.note_triggered() {
            lane.begin();
        }
        lane
    }

    fn begin(&mut self) {
        self.shape.start();
        self.running = true;
    }

    fn trigger_from_normalized(&mut self, value: f32) {
        self.trigger = trigger_from_normalized(value);
        // Switching to a free-running policy starts it immediately.
        if !self.trigger.note_triggered() && !self.running {
            self.begin();
        }
    }
}

impl Consumer for ModLaneConsumer {
    fn consume(&mut self, input: &Input, _out: &mut OutputEvents) -> Routing {
        match *input {
            Input::ControlUpdate { control, value, .. } => {
                if control == TRIGGER_SLOT {
                    self.trigger_from_normalized(value);
                    Routing::Consumed
                } else if self.shape.control_slot_value(control).is_some() {
                    self.shape.set_control(control, value);
                    Routing::Consumed
                } else {
                    Routing::Forward
                }
            }
            Input::ModeSet { index, .. } => {
                if index < self.shape.mode_count() {
                    self.shape.set_mode(index);
                    Routing::Consumed
                } else {
                    Routing::Forward
                }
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
                self.shape.gate(true);
                if self.trigger.note_triggered() {
                    self.begin();
                }
            }
            crate::core::Gate::Stop => {
                self.gate_open = false;
                self.shape.gate(false);
            }
        }
    }
}

impl Timed for ModLaneConsumer {
    fn advance(&mut self, delta_ms: u32) -> Option<OutputEvents> {
        if !self.running {
            return None;
        }
        match self.shape.advance(delta_ms) {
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
        if slot == TRIGGER_SLOT {
            Some(self.trigger.index() as f32 / (Trigger::COUNT - 1) as f32)
        } else {
            self.shape.control_slot_value(slot)
        }
    }

    fn set_control(&mut self, slot: u8, value: f32) {
        if slot == TRIGGER_SLOT {
            self.trigger_from_normalized(value);
        } else {
            self.shape.set_control(slot, value);
        }
    }

    fn mode_count(&self) -> u8 {
        self.shape.mode_count()
    }

    fn mode_index(&self) -> u8 {
        self.shape.mode_index()
    }

    fn set_mode(&mut self, index: u8) {
        self.shape.set_mode(index);
    }
}

/// Maps a normalized value onto the three trigger variants.
fn trigger_from_normalized(value: f32) -> Trigger {
    let steps = (Trigger::COUNT - 1) as f32;
    Trigger::from_index(libm::roundf(value.clamp(0.0, 1.0) * steps) as u8)
}
