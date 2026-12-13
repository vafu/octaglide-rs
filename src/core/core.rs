use heapless::Vec;

use crate::output::{OutputMessage, OutputSender};

use super::consumers::{Glider, ModLaneConsumer, Noop, Octave, Quantizer, SlotConsumer};
use super::routing::{Kind, PATCH, ROUTES};
use super::scales::ScaleLibrary;
use super::tempo::{ClockShared, ClockSource, MidiClock};
use super::{LaneScheduler, VoiceOutput};
use super::{
    Core, HeldNotes, Input, MAX_VOICES, NoteKind, NoteTransition, OutputEvents, Slot, Voice,
    VoiceId,
};

/// Core owns the scale catalog and the voice consumers.
impl Core {
    pub fn new(output: OutputSender) -> Self {
        Self::build(output, None)
    }

    /// Builds a core that follows the hardware clock without per-tick events.
    pub fn with_clock(output: OutputSender, clock: &'static ClockShared) -> Self {
        Self::build(output, Some(clock))
    }

    fn build(output: OutputSender, clock_source: Option<&'static ClockShared>) -> Self {
        let mut voices = Vec::new();
        for index in 0..MAX_VOICES {
            let id = VoiceId(index as u8);
            let mut slots = [const { SlotConsumer::Noop(Noop) }; super::SLOT_COUNT as usize];
            for (slot, kind) in slots.iter_mut().zip(PATCH.iter()) {
                *slot = consumer_for(*kind, id);
            }
            voices
                .push(Voice {
                    slots,
                    notes: HeldNotes::new(),
                })
                .unwrap();
        }
        let scales = ScaleLibrary::builtin();
        for voice in voices.iter_mut() {
            voice.refresh_all_scales(&scales);
        }
        Core {
            voices,
            output,
            scales,
            clock: MidiClock::new(),
            clock_source,
            scheduler: LaneScheduler::new(),
        }
    }

    pub async fn process(&mut self, input: Input) -> super::Routed {
        match input {
            Input::Note(transition) => {
                let voice = transition.voice;
                let Some(target) = self.voice_mut(voice) else {
                    return super::Routed::Unhandled;
                };
                let transition = update_notes(&mut target.notes, transition);
                let outputs = target.process_note(&ROUTES, transition);
                self.emit(outputs).await;
                super::Routed::Handled
            }
            Input::Control { voice, cc, .. } => {
                let Some(slot) = ROUTES.cc_slot(cc) else {
                    return super::Routed::Unhandled;
                };
                let Some(target) = self.voice_mut(voice) else {
                    return super::Routed::Unhandled;
                };
                let outputs = target.process_addressed(Slot(slot), input);
                self.emit(outputs).await;
                super::Routed::Handled
            }
            Input::ControlUpdate { voice, slot, .. } | Input::ModeSet { voice, slot, .. } => {
                let outputs = {
                    let Core { voices, scales, .. } = self;
                    let Some(target) = voices.get_mut(voice.0 as usize) else {
                        return super::Routed::Unhandled;
                    };
                    let outputs = target.process_addressed(slot, input);
                    target.refresh_scales(scales, slot);
                    outputs
                };
                self.emit(outputs).await;
                super::Routed::Handled
            }
            Input::Clock { kind, at_ms } => {
                let restart = matches!(kind, super::ClockKind::Start);
                self.clock.on_event(kind, at_ms);
                if restart {
                    for voice in self.voices.iter_mut() {
                        voice.reset_clock();
                    }
                }
                super::Routed::Handled
            }
            Input::Toggle {
                voice,
                slot,
                index,
                on,
            } => {
                let Some(target) = self.voice_mut(voice) else {
                    return super::Routed::Unhandled;
                };
                target.process_toggle(slot, index, on);
                super::Routed::Handled
            }
            Input::PitchBend { voice, .. } => {
                let outputs = {
                    let Core { voices, .. } = self;
                    let Some(target) = voices.get_mut(voice.0 as usize) else {
                        return super::Routed::Unhandled;
                    };
                    target.process_pitch_bend(&ROUTES, input)
                };
                self.emit(outputs).await;
                super::Routed::Handled
            }
        }
    }

    /// Advances every timed consumer by one tick.
    pub async fn advance(&mut self, delta_ms: u32) {
        if let Some(shared) = self.clock_source {
            if self.clock.sync(shared.snapshot(), delta_ms) {
                for voice in self.voices.iter_mut() {
                    voice.reset_clock();
                }
            }
        } else {
            self.clock.advance(delta_ms);
        }
        let clock = self.clock.state();
        self.scheduler.tick(delta_ms);
        let mut immediate = OutputEvents::new();
        for index in 0..self.voices.len() {
            let outputs = {
                let voice = &mut self.voices[index];
                voice.set_clock(clock);
                voice.advance(delta_ms)
            };
            for msg in outputs {
                if let VoiceOutput::Control { voice, lane, value, resolution } = msg {
                    if let Some(mut demand) = self.voice(voice).and_then(|v| v.lane_demand(lane)) {
                        demand.value = value;
                        demand.resolution = resolution;
                        self.scheduler.offer(demand);
                    }
                } else if immediate.push(msg).is_err() {
                    log::warn!("immediate output overflow");
                }
            }
        }
        self.emit(immediate).await;
        while let Some(demand) = self.scheduler.next() {
            self.emit(core::iter::once(VoiceOutput::Control {
                voice: demand.voice,
                lane: demand.lane,
                value: demand.value,
                resolution: demand.resolution,
            }))
            .await;
        }
    }

    pub fn snapshot(&self, voice: VoiceId, slot: Slot) -> Option<super::ConsumerSnapshot> {
        self.voice(voice).and_then(|voice| voice.snapshot(slot))
    }

    /// Live status of the consumer at `voice`/`slot`, plus the voice's lanes.
    ///
    /// Pure query: the address comes from the caller, so core holds no
    /// selection state.
    pub fn status(&self, voice: VoiceId, slot: Slot) -> super::Status {
        let Some(target) = self.voice(voice) else {
            return super::Status {
                consumer: None,
                activity: super::Activity::Idle,
                lanes: [None; super::LANE_COUNT],
                bpm: self.clock.bpm(),
            };
        };
        super::Status {
            consumer: target.snapshot(slot),
            activity: target.activity(slot),
            lanes: target.lane_levels(),
            bpm: self.clock.bpm(),
        }
    }

    fn voice(&self, id: VoiceId) -> Option<&Voice> {
        self.voices.get(id.0 as usize)
    }

    fn voice_mut(&mut self, id: VoiceId) -> Option<&mut Voice> {
        self.voices.get_mut(id.0 as usize)
    }

    async fn emit(&mut self, messages: impl IntoIterator<Item = super::VoiceOutput>) {
        for msg in messages {
            if self.output.is_full() {
                crate::output::note_full();
            }
            if self.output.send(OutputMessage::Semantic(msg)).await.is_err() {
                log::warn!("output channel closed (semantic)");
            }
        }
    }
}

/// The single `Kind -> SlotConsumer` bridge; there is no second patch literal.
///
/// Each consumer constructs itself from its own declarations, so per-slot
/// policy (e.g. which shape a lane starts in) is not repeated here.
fn consumer_for(kind: Kind, id: VoiceId) -> SlotConsumer {
    match kind {
        Kind::Noop => SlotConsumer::Noop(Noop),
        Kind::Quantizer => SlotConsumer::Quantizer(Quantizer::new()),
        Kind::Octave => SlotConsumer::Octave(Octave::new()),
        Kind::Glider => SlotConsumer::Glider(Glider::new(id)),
        // The lane itself knows which shape it starts in.
        Kind::ModLane { lane } => SlotConsumer::ModLane(ModLaneConsumer::new(id, lane)),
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
