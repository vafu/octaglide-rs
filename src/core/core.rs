use heapless::Vec;

use crate::output::{OutputMessage, OutputSender};

use super::consumers::{Glider, ModLaneConsumer, Noop, Octave, SlotConsumer};
use super::{
    Core, HeldNotes, Input, NoteKind, NoteTransition, OutputEvents, Selection, Voice, VoiceId,
    MAX_VOICES,
};

impl Core {
    pub fn new(output: OutputSender) -> Self {
        let mut voices = Vec::new();
        for index in 0..MAX_VOICES {
            let id = VoiceId(index as u8);
            // Default patch: 0-3 Sequencing (empty), 4-5 Voicing, 8-9 LFOs
            // (MOD1/MOD2), 10-11 envelopes (MOD3/MOD4), 12-15 Reserved. Empty
            // slots hold `Noop`. Mod N maps to CC N.
            voices
                .push(Voice {
                    slots: [
                        SlotConsumer::Noop(Noop),
                        SlotConsumer::Noop(Noop),
                        SlotConsumer::Noop(Noop),
                        SlotConsumer::Noop(Noop),
                        SlotConsumer::Octave(Octave::new(id)),
                        SlotConsumer::Glider(Glider::new(id)),
                        SlotConsumer::Noop(Noop),
                        SlotConsumer::Noop(Noop),
                        SlotConsumer::ModLane(ModLaneConsumer::lfo(id, 0)),
                        SlotConsumer::ModLane(ModLaneConsumer::lfo(id, 1)),
                        SlotConsumer::ModLane(ModLaneConsumer::envelope(id, 2)),
                        SlotConsumer::ModLane(ModLaneConsumer::envelope(id, 3)),
                        SlotConsumer::Noop(Noop),
                        SlotConsumer::Noop(Noop),
                        SlotConsumer::Noop(Noop),
                        SlotConsumer::Noop(Noop),
                    ],
                    notes: HeldNotes::new(),
                })
                .unwrap();
        }
        Core { voices, output }
    }

    pub async fn process(&mut self, input: Input) {
        match input {
            Input::Note(transition) => {
                let voice = transition.voice;
                let Some(target) = self.voice_mut(voice) else {
                    return;
                };
                let transition = update_notes(&mut target.notes, transition);
                let outputs = target.process_note(transition);
                self.emit(outputs).await;
            }
            Input::ControlUpdate { voice, slot, .. } | Input::ModeSet { voice, slot, .. } => {
                if let Some(target) = self.voice_mut(voice) {
                    let outputs = target.process_addressed(slot, input);
                    self.emit(outputs).await;
                }
            }
        }
    }

    /// Advances every timed consumer by one tick.
    pub async fn advance(&mut self, delta_ms: u32) {
        let mut out = OutputEvents::new();
        for voice in self.voices.iter_mut() {
            for msg in voice.advance(delta_ms) {
                out.push(msg).ok();
            }
        }
        self.emit(out).await;
    }

    pub fn snapshot(&self, voice: VoiceId, slot: u8) -> Option<super::ConsumerSnapshot> {
        self.voice(voice).and_then(|voice| voice.snapshot(slot))
    }

    fn voice(&self, id: VoiceId) -> Option<&Voice> {
        self.voices.get(id.0 as usize)
    }

    fn voice_mut(&mut self, id: VoiceId) -> Option<&mut Voice> {
        self.voices.get_mut(id.0 as usize)
    }

    async fn emit(&mut self, messages: impl IntoIterator<Item = super::VoiceOutput>) {
        for msg in messages {
            self.output.send(OutputMessage::Semantic(msg)).await.ok();
        }
    }
}

fn update_notes(notes: &mut HeldNotes, transition: NoteTransition) -> NoteTransition {
    match transition.kind {
        NoteKind::Press => {
            let result = notes.press(transition.note);
            NoteTransition {
                previous_top: result.previous_top,
                was_top: false,
                new_top: None,
                any_held: notes.any_held(),
                ..transition
            }
        }
        NoteKind::Release => {
            let result = notes.release(transition.note);
            NoteTransition {
                previous_top: None,
                was_top: result.is_some_and(|r| r.was_top),
                new_top: result.and_then(|r| r.new_top),
                any_held: notes.any_held(),
                ..transition
            }
        }
    }
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            voice: VoiceId(0),
            slot: 10,
        }
    }
}
