//! Glide: a voicing consumer that slides between notes with pitch bend.

use crate::core::{
    Controllable, Input, NoteKind, NoteTransition, Observable, OutputEvents, Switchable, Timed,
    VoiceId, VoiceOutput,
};

use super::Mutator;

pub mod params;
pub use self::params::GlideParams;

const FALLBACK_BEND_RANGE_SEMITONES: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlideControl {
    Enabled,
    NoteOnVelocity,
    BendRange,
    Duration,
}

impl GlideControl {
    const MAP: [Option<GlideControl>; crate::core::CONTROL_SLOTS] = [
        Some(GlideControl::Enabled),
        Some(GlideControl::NoteOnVelocity),
        Some(GlideControl::BendRange),
        Some(GlideControl::Duration),
        None,
        None,
        None,
        None,
    ];

    fn for_slot(slot: u8) -> Option<Self> {
        Self::MAP.get(slot as usize).copied().flatten()
    }
}

/// A voicing consumer that slides between notes with pitch bend.
///
/// Owns both the user parameters and the running slide, if any.
#[derive(Debug)]
pub struct Glider {
    voice: VoiceId,
    params: GlideParams,
    /// The in-progress slide, from one pitch to another.
    slide: Option<Slide>,
    /// Pitch of the note that should be sounding right now, in cents.
    current_cents: i32,
    /// Key of the note that should be sounding right now.
    current_key: u8,
    /// Last incoming pitch bend, `-1..=1` of the bend range.
    bend_in: f32,
}

/// Position of the slide currently in flight.
#[derive(Debug)]
struct Slide {
    from_cents: i32,
    to_key: u8,
    to_cents: i32,
    /// The note actually sounding right now.
    active_note: u8,
    elapsed_ms: u32,
}

impl Slide {
    fn new(from_key: u8, from_cents: i32, to_key: u8, to_cents: i32) -> Self {
        Self {
            from_cents,
            to_key,
            to_cents,
            active_note: from_key,
            elapsed_ms: 0,
        }
    }
}

impl Glider {
    pub fn new(voice: VoiceId) -> Self {
        Self {
            voice,
            params: GlideParams::INITIAL,
            slide: None,
            current_cents: 0,
            current_key: 0,
            bend_in: 0.0,
        }
    }

    fn set(&mut self, control: GlideControl, value: f32) {
        match control {
            GlideControl::Enabled => self.params.enabled = value >= 0.5,
            GlideControl::NoteOnVelocity => {
                self.params.note_on_velocity =
                    libm::roundf(1.0 + value.clamp(0.0, 1.0) * 126.0) as u8
            }
            GlideControl::BendRange => {
                self.params.bend_range_semitones = 1.0 + value.clamp(0.0, 1.0) * 23.0
            }
            GlideControl::Duration => {
                self.params.duration_ms = libm::roundf(value.clamp(0.0, 1.0) * 4000.0) as u32
            }
        }
        if !self.params.enabled
            && let Some(slide) = self.slide.take()
        {
            // Snapping to the slide target keeps the pitch where it was going.
            self.current_key = slide.to_key;
            self.current_cents = slide.to_cents;
        }
    }

    fn get(&self, control: GlideControl) -> f32 {
        match control {
            GlideControl::Enabled => (self.params.enabled as u8) as f32,
            GlideControl::NoteOnVelocity => {
                self.params.note_on_velocity.saturating_sub(1) as f32 / 126.0
            }
            GlideControl::BendRange => {
                ((self.params.bend_range_semitones - 1.0) / 23.0).clamp(0.0, 1.0)
            }
            GlideControl::Duration => self.params.duration_ms as f32 / 4000.0,
        }
    }

    fn bend_range(&self) -> f32 {
        let range = self.params.bend_range_semitones;
        if range > 0.0 {
            range
        } else {
            FALLBACK_BEND_RANGE_SEMITONES
        }
    }

    /// Starts a slide, or emits the microtonal offset directly when there is
    /// nothing to slide from.
    fn handle_note_on(&mut self, transition: &NoteTransition) -> OutputEvents {
        let mut out = OutputEvents::new();
        let to_cents = transition.note as i32 * 100 + transition.detune_cents as i32;
        if self.params.enabled
            && let Some(previous) = transition.previous_top
        {
            self.slide = Some(Slide::new(
                previous,
                self.current_cents,
                transition.note,
                to_cents,
            ));
        } else {
            self.current_key = transition.note;
            self.current_cents = to_cents;
            let amount = self.static_amount();
            if amount != 0.0 {
                out.push(VoiceOutput::PitchBend {
                    voice: self.voice,
                    amount,
                })
                .ok();
            }
        }
        out
    }

    /// The bend for the current note, with any incoming player bend added.
    fn static_amount(&self) -> f32 {
        let offset = (self.current_cents - self.current_key as i32 * 100) as f32 / 100.0;
        (offset / self.bend_range() + self.bend_in).clamp(-1.0, 1.0)
    }

    /// Returns the messages needed to release the current slide.
    ///
    /// A slide that ends without a new target must zero the pitch bend,
    /// otherwise the wire stays bent after the last note is released.
    fn handle_note_off(&mut self, transition: &NoteTransition) -> OutputEvents {
        let mut out = OutputEvents::new();
        if self.params.enabled
            && transition.was_top
            && let Some(last_held) = transition.new_top
        {
            self.slide = Some(Slide::new(
                transition.note,
                self.current_cents,
                last_held,
                last_held as i32 * 100,
            ));
            return out;
        }
        self.slide = None;
        if !transition.any_held {
            self.current_key = 0;
            self.current_cents = 0;
            out.push(VoiceOutput::PitchBend {
                voice: self.voice,
                amount: self.bend_in.clamp(-1.0, 1.0),
            })
            .ok();
        }
        out
    }

    /// Emits note and bend messages for the slide at `progress` (0..=1).
    fn emit(&mut self, progress: f32) -> OutputEvents {
        let bend_range = self.bend_range();
        let velocity = self.params.note_on_velocity;
        let voice = self.voice;
        let bend_in = self.bend_in;
        let Some(slide) = self.slide.as_mut() else {
            return OutputEvents::new();
        };
        let mut messages = OutputEvents::new();
        if slide.from_cents == slide.to_cents {
            return messages;
        }

        let span = (slide.to_cents - slide.from_cents) as f32;
        let inter_cents = slide.from_cents as f32 + span * progress;

        let (new_active_note, req_ct) = {
            let dest_ct = (inter_cents - slide.to_key as f32 * 100.0) / 100.0;
            if dest_ct.abs() <= bend_range {
                (slide.to_key, dest_ct)
            } else {
                let active_ct = (inter_cents - slide.active_note as f32 * 100.0) / 100.0;
                if active_ct.abs() <= bend_range {
                    (slide.active_note, active_ct)
                } else {
                    let cents = libm::roundf(inter_cents / 100.0);
                    let note = (cents as i32).clamp(0, 127) as u8;
                    (note, (inter_cents - cents * 100.0) / 100.0)
                }
            }
        };

        if new_active_note != slide.active_note {
            messages
                .push(VoiceOutput::NoteOn {
                    voice,
                    note: new_active_note,
                    velocity,
                })
                .ok();
            if slide.active_note != 0 {
                messages
                    .push(VoiceOutput::NoteOff {
                        voice,
                        note: slide.active_note,
                        velocity: 0,
                    })
                    .ok();
            }
            slide.active_note = new_active_note;
        }

        messages
            .push(VoiceOutput::PitchBend {
                voice,
                amount: (req_ct / bend_range + bend_in).clamp(-1.0, 1.0),
            })
            .ok();
        messages
    }
}

impl Mutator for Glider {
    const ACCEPTS_NOTES: bool = true;

    fn mutate(&mut self, input: &mut Input, out: &mut OutputEvents) {
        match input {
            Input::Note(transition) => match transition.kind {
                NoteKind::Press if transition.velocity > 0 => {
                    let pressed = *transition;
                    for msg in self.handle_note_on(&pressed) {
                        if out.push(msg).is_err() {
                            log::warn!("glide output overflow");
                        }
                    }
                }
                NoteKind::Release => {
                    let released = *transition;
                    for msg in self.handle_note_off(&released) {
                        if out.push(msg).is_err() {
                            log::warn!("glide output overflow");
                        }
                    }
                }
                NoteKind::Press => {}
            },
            Input::ControlUpdate { control, value, .. } => {
                if GlideControl::for_slot(*control).is_some() {
                    let had_slide = self.slide.is_some();
                    self.set_control(*control, *value);
                    if had_slide && self.slide.is_none() {
                        out.push(VoiceOutput::PitchBend {
                            voice: self.voice,
                            amount: self.static_amount(),
                        })
                        .ok();
                    }
                }
            }
            Input::PitchBend { value, .. } => {
                self.bend_in = value.clamp(-1.0, 1.0);
                if self.slide.is_none() {
                    out.push(VoiceOutput::PitchBend {
                        voice: self.voice,
                        amount: self.static_amount(),
                    })
                    .ok();
                }
            }
            _ => {}
        }
    }
}

impl Controllable for Glider {
    fn control_slot_value(&self, slot: u8) -> Option<f32> {
        GlideControl::for_slot(slot).map(|control| self.get(control))
    }

    fn set_control(&mut self, slot: u8, value: f32) {
        if let Some(control) = GlideControl::for_slot(slot) {
            self.set(control, value);
        }
    }
}

impl Switchable for Glider {}

impl Observable for Glider {}

impl Timed for Glider {
    fn advance(&mut self, delta_ms: u32) -> Option<OutputEvents> {
        let duration = self.params.duration_ms.max(1);
        let (elapsed, to_key, to_cents) = {
            let slide = self.slide.as_mut()?;
            slide.elapsed_ms = slide.elapsed_ms.saturating_add(delta_ms);
            (slide.elapsed_ms, slide.to_key, slide.to_cents)
        };
        let progress = (elapsed as f32 / duration as f32).clamp(0.0, 1.0);
        let messages = self.emit(progress);
        if progress >= 1.0 {
            self.current_key = to_key;
            self.current_cents = to_cents;
            self.slide = None;
        }
        Some(messages)
    }
}
