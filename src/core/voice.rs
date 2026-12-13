use super::consumers::Mutator;
use super::{
    Activity, Controllable, Input, LANE_COUNT, NoteKind, NoteTransition, Observable, OutputEvents,
    Routes, Slot, SlotConsumer, Switchable, Timed, Voice, VoiceOutput,
};

impl Voice {
    /// Runs one note edge through the ordered note chain.
    ///
    /// Each note mutator rewrites the shared transition in place; auxiliary
    /// output (slide notes, pitch bends) is collected. The runner emits the
    /// final note exactly once, then the aux output.
    pub(super) fn process_note(
        &mut self,
        routes: &Routes,
        transition: NoteTransition,
    ) -> OutputEvents {
        let mut out = OutputEvents::new();
        let mut current = Input::Note(transition);

        for &slot in &routes.note[..routes.note_len as usize] {
            let Some(consumer) = self.slots.get_mut(slot as usize) else {
                continue;
            };
            consumer.mutate(&mut current, &mut out);
        }

        if let Input::Note(transition) = current {
            let note = match transition.kind {
                NoteKind::Press => VoiceOutput::NoteOn {
                    voice: transition.voice,
                    note: transition.note,
                    velocity: transition.velocity,
                },
                NoteKind::Release => VoiceOutput::NoteOff {
                    voice: transition.voice,
                    note: transition.note,
                    velocity: transition.velocity,
                },
            };
            if out.push(note).is_err() {
                log::warn!("voice output overflow (note)");
            }
        }

        out
    }

    /// Runs one addressed event (UI edit or routed CC) through exactly one slot.
    /// Runs an incoming pitch bend through the note chain.
    ///
    /// Only pitch-owning consumers (the Glider) react; everything else
    /// ignores it.
    pub(super) fn process_pitch_bend(&mut self, routes: &Routes, mut input: Input) -> OutputEvents {
        let mut out = OutputEvents::new();
        for &slot in &routes.note[..routes.note_len as usize] {
            let Some(consumer) = self.slots.get_mut(slot as usize) else {
                continue;
            };
            consumer.mutate(&mut input, &mut out);
        }
        out
    }

    /// Passes the transport tempo to every consumer before the tick.
    pub(super) fn set_clock(&mut self, clock: super::ClockState) {
        for consumer in self.slots.iter_mut() {
            consumer.set_clock(clock);
        }
    }

    /// Aligns every clocked consumer to a transport restart.
    pub(super) fn reset_clock(&mut self) {
        for consumer in self.slots.iter_mut() {
            consumer.reset_clock();
        }
    }

    /// Applies one of a consumer's togglable controls.
    pub(super) fn process_toggle(&mut self, slot: Slot, index: u8, on: bool) {
        if let Some(consumer) = self.slots.get_mut(slot.as_usize()) {
            consumer.set_toggle(index, on);
        }
    }

    /// Re-resolves the consumer at `slot` against a scale library.
    pub(super) fn refresh_scales(&mut self, library: &super::scales::ScaleLibrary, slot: Slot) {
        if let Some(consumer) = self.slots.get_mut(slot.as_usize()) {
            consumer.refresh_scales(library);
        }
    }

    /// Re-resolves every consumer against a scale library.
    pub(super) fn refresh_all_scales(&mut self, library: &super::scales::ScaleLibrary) {
        for consumer in self.slots.iter_mut() {
            consumer.refresh_scales(library);
        }
    }

    pub(super) fn process_addressed(&mut self, slot: Slot, mut input: Input) -> OutputEvents {
        let Some(consumer) = self.slots.get_mut(slot.as_usize()) else {
            return OutputEvents::new();
        };
        let mut out = OutputEvents::new();
        consumer.mutate(&mut input, &mut out);
        out
    }

    pub(super) fn advance(&mut self, delta_ms: u32) -> OutputEvents {
        let mut out = OutputEvents::new();
        for consumer in self.slots.iter_mut() {
            if let Some(messages) = consumer.advance(delta_ms) {
                for msg in messages {
                    if out.push(msg).is_err() {
                        log::warn!("voice output overflow (advance)");
                    }
                }
            }
        }
        out
    }

    pub(super) fn lane_demand(&self, lane: u8) -> Option<super::LaneDemand> {
        self.slots.iter().find_map(|consumer| match consumer {
            SlotConsumer::ModLane(lane_consumer) if lane_consumer.lane() == lane => {
                Some(lane_consumer.demand())
            }
            _ => None,
        })
    }

    pub(super) fn snapshot(&self, slot: Slot) -> Option<super::ConsumerSnapshot> {
        Some(self.slots.get(slot.as_usize())?.snapshot())
    }

    pub(super) fn activity(&self, slot: Slot) -> Activity {
        self.slots
            .get(slot.as_usize())
            .map_or(Activity::Idle, SlotConsumer::activity)
    }

    /// Current output level of each modulation lane, indexed by lane number.
    ///
    /// Walks the live slots so it never depends on a separate patch copy.
    pub(super) fn lane_levels(&self) -> [Option<f32>; LANE_COUNT] {
        let mut levels = [None; LANE_COUNT];
        for consumer in &self.slots {
            if let SlotConsumer::ModLane(lane) = consumer {
                let index = lane.lane() as usize;
                if let Some(slot) = levels.get_mut(index) {
                    *slot = lane.output_level();
                }
            }
        }
        levels
    }
}

impl SlotConsumer {
    pub(super) fn set_clock(&mut self, clock: super::ClockState) {
        if let Self::ModLane(lane) = self {
            lane.set_clock(clock);
        }
    }

    pub(super) fn reset_clock(&mut self) {
        if let Self::ModLane(lane) = self {
            lane.reset_clock();
        }
    }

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
            toggles: [self.toggle(0), self.toggle(1), self.toggle(2), self.toggle(3)],
            text: self.text(),
            turing: self.turing_state(),
        }
    }

    pub(super) fn turing_state(&self) -> Option<super::TuringState> {
        match self {
            Self::ModLane(lane) => lane.turing_state(),
            _ => None,
        }
    }

    pub(super) fn refresh_scales(&mut self, library: &super::scales::ScaleLibrary) {
        if let Self::Quantizer(quantizer) = self {
            quantizer.refresh(library);
        }
    }

    pub(super) fn text(&self) -> Option<super::QuantizerText> {
        match self {
            Self::Quantizer(quantizer) => Some(quantizer.text()),
            _ => None,
        }
    }

    pub(super) fn kind(&self) -> super::Kind {
        match self {
            Self::Noop(_) => super::Kind::Noop,
            Self::Octave(_) => super::Kind::Octave,
            Self::Glider(_) => super::Kind::Glider,
            Self::ModLane(lane) => super::Kind::ModLane { lane: lane.lane() },
            Self::Quantizer(_) => super::Kind::Quantizer,
        }
    }
}
