use super::{
    Consumer, Controllable, Gate, Input, NoteKind, NoteRole, NoteTransition, OutputEvents,
    Routing, Slot, SlotConsumer, Switchable, Timed, Voice, VoiceOutput,
};

impl Voice {
    /// Fans one note edge out by each slot's [`NoteRole`].
    ///
    /// Voicing consumers receive the full note (and may retarget it for later
    /// slots); modulation lanes receive only content-free gate edges.
    pub(super) fn process_note(&mut self, transition: NoteTransition) -> OutputEvents {
        let mut out = OutputEvents::new();
        let mut current = transition;
        let gate = gate_for(transition);

        for consumer in self.slots.iter_mut() {
            match consumer.note_role() {
                NoteRole::None => {}
                NoteRole::Gate => {
                    if let Some(gate) = gate {
                        consumer.gate(gate);
                    }
                }
                NoteRole::Full => {
                    let mut produced = OutputEvents::new();
                    let routing = consumer.consume(&Input::Note(current), &mut produced);

                    if routing == Routing::Consumed && !produced.is_empty() {
                        if let Some(next) = retarget(&produced, current) {
                            current = next;
                        }
                    }
                    for msg in produced {
                        out.push(msg).ok();
                    }
                }
            }
        }

        out
    }

    /// Runs one addressed event through exactly one slot.
    pub(super) fn process_addressed(&mut self, slot: Slot, input: Input) -> OutputEvents {
        let Some(consumer) = self.slots.get_mut(slot.as_usize()) else {
            return OutputEvents::new();
        };
        let mut out = OutputEvents::new();
        consumer.consume(&input, &mut out);
        out
    }

    pub(super) fn advance(&mut self, delta_ms: u32) -> OutputEvents {
        let mut out = OutputEvents::new();
        for consumer in self.slots.iter_mut() {
            if let Some(messages) = consumer.advance(delta_ms) {
                for msg in messages {
                    out.push(msg).ok();
                }
            }
        }
        out
    }

    pub(super) fn snapshot(&self, slot: Slot) -> Option<super::ConsumerSnapshot> {
        Some(self.slots.get(slot.as_usize())?.snapshot())
    }
}

/// The gate edge a note transition implies, or `None` if it changes nothing.
fn gate_for(transition: NoteTransition) -> Option<Gate> {
    match transition.kind {
        NoteKind::Press => Some(Gate::Start),
        NoteKind::Release if !transition.any_held => Some(Gate::Stop),
        NoteKind::Release => None,
    }
}

fn retarget(produced: &OutputEvents, current: NoteTransition) -> Option<NoteTransition> {
    produced.iter().find_map(|msg| match *msg {
        VoiceOutput::NoteOn { note, velocity, .. } if current.kind == NoteKind::Press => {
            Some(NoteTransition { note, velocity, ..current })
        }
        VoiceOutput::NoteOff { note, velocity, .. } if current.kind == NoteKind::Release => {
            Some(NoteTransition { note, velocity, ..current })
        }
        _ => None,
    })
}

impl SlotConsumer {
    pub(super) fn snapshot(&self) -> super::ConsumerSnapshot {
        let mut controls = [None; super::CONTROL_SLOTS];
        for (slot, value) in controls.iter_mut().enumerate() {
            *value = self.control_slot_value(slot as u8);
        }
        super::ConsumerSnapshot {
            kind: self.kind(),
            controls,
            modes: [
                self.mode_index(super::ModeAxis::Main),
                self.mode_index(super::ModeAxis::Secondary),
            ],
            mode_counts: [
                self.mode_count(super::ModeAxis::Main),
                self.mode_count(super::ModeAxis::Secondary),
            ],
        }
    }

    pub(super) fn kind(&self) -> super::ConsumerKind {
        match self {
            Self::Noop(_) => super::ConsumerKind::Noop,
            Self::Octave(_) => super::ConsumerKind::Octave,
            Self::Glider(_) => super::ConsumerKind::Glider,
            Self::ModLane(_) => super::ConsumerKind::ModTrigger,
        }
    }
}
