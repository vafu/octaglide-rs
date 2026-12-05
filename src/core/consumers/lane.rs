//! A modulation lane: the slot occupant that owns trigger policy and timing.
//!
//! The lane is the only thing that interprets [`Trigger`]. It drives one shape
//! — an envelope (AD/AR/ADSR) or an LFO — and emits that shape's level as a
//! `VoiceOutput::Control` on its output slot. Envelope and LFO share one mode
//! space: modes 0..=2 are the envelope types, mode 3 is the LFO.

use crate::core::{
    Controllable, Consumer, Input, Modulation, OutputEvents, Routing, Timed, Trigger, VoiceId,
    VoiceOutput,
};

use super::envelope::Envelope;
use super::lfo::Lfo;

/// Total selectable modes: AD, AR, ADSR, LFO.
const MODE_COUNT: u8 = 4;
/// Mode index of the LFO shape.
const LFO_MODE: u8 = 3;

/// Owns the shapes plus the trigger policy and timing that drive them.
#[derive(Debug)]
pub struct ModLaneConsumer {
    voice: VoiceId,
    output_slot: u8,
    trigger: Trigger,
    envelope: Envelope,
    lfo: Lfo,
    /// Active mode: 0=AD, 1=AR, 2=ADSR, 3=LFO.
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
            envelope: Envelope::new(),
            lfo: Lfo::new(),
            mode: 0,
            running: false,
            gate_open: false,
        }
    }

    fn is_lfo(&self) -> bool {
        self.mode == LFO_MODE
    }

    fn shape_mut(&mut self) -> &mut dyn Modulation {
        if self.is_lfo() {
            &mut self.lfo
        } else {
            &mut self.envelope
        }
    }

    fn begin(&mut self) {
        self.shape_mut().start();
        self.running = true;
    }

    /// Sets the trigger policy. Kept separate from slider control slots.
    pub fn set_trigger(&mut self, trigger: Trigger) {
        self.trigger = trigger;
        if !trigger.note_triggered() && !self.running {
            self.begin();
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
            Input::ModeSet { index, .. } => {
                if index < MODE_COUNT {
                    self.set_mode(index);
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
        if self.is_lfo() {
            self.lfo.control_slot_value(slot)
        } else {
            self.envelope.control_slot_value(slot)
        }
    }

    fn set_control(&mut self, slot: u8, value: f32) {
        if self.is_lfo() {
            self.lfo.set_control(slot, value);
        } else {
            self.envelope.set_control(slot, value);
        }
    }

    fn mode_count(&self) -> u8 {
        MODE_COUNT
    }

    fn mode_index(&self) -> u8 {
        self.mode
    }

    fn set_mode(&mut self, index: u8) {
        if index >= MODE_COUNT {
            return;
        }
        let changed = index != self.mode;
        self.mode = index;
        if index < LFO_MODE {
            self.envelope.set_mode(index);
        }
        if changed {
            // Start the newly active shape: the LFO free-runs; an envelope
            // only starts if a note is currently held.
            if self.is_lfo() {
                self.begin();
            } else if self.gate_open {
                self.begin();
            } else {
                self.running = false;
            }
        }
    }
}
