use heapless::Vec;

use crate::{
    core::{ConsumerSnapshot, Input, Kind, MAX_VOICES, ModeAxis, Status, VoiceId},
    ui::{DisplaySnapshot, Selection, UiWriter},
};

use super::section::Section;
use super::selection::LANES_PER_SECTION;
use super::snapshot::{model, playhead};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    pub idx: u8,
    pub voices: [VoiceId; MAX_VOICES],
    pub count: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiEvent {
    Slider { index: u8, value: u16 },
    Encoder { increment: bool },
    EncoderClick { pressed: bool },
    Button { index: u8, pressed: bool },
    UsbConnection { connected: bool },
}

pub struct Controller {
    writer: UiWriter,
    tracks: [Track; MAX_VOICES],
    selected: Selection,
    encoder_held: bool,
    /// Shift is held, for gestures that use it as a modifier.
    shift_held: bool,
    /// True when the current encoder hold was used for something else.
    encoder_used: bool,
    captured_buttons: u8,
    armed_buttons: u8,
    lane_buttons: u8,
    sliders: [Option<u16>; 4],
    picked_up: [[bool; 2]; 4],
    usb_connected: bool,
    last_published: Option<DisplaySnapshot>,
}

impl Controller {
    pub fn new(writer: UiWriter) -> Self {
        let mut tracks = [Track {
            idx: 0,
            voices: [VoiceId(0); MAX_VOICES],
            count: 0,
        }; MAX_VOICES];
        for (index, track) in tracks.iter_mut().enumerate() {
            track.idx = index as u8;
            track.voices[0] = VoiceId(index as u8);
            track.count = 1;
        }
        Self {
            writer,
            tracks,
            selected: Selection::default(),
            encoder_held: false,
            shift_held: false,
            encoder_used: false,
            captured_buttons: 0,
            armed_buttons: 0,
            lane_buttons: 0,
            sliders: [None; 4],
            picked_up: [[false; 2]; 4],
            usb_connected: false,
            last_published: None,
        }
    }

    pub fn reset_pickup(&mut self) {
        self.picked_up = [[false; 2]; 4];
    }

    pub fn selected(&self) -> Selection {
        self.selected
    }


    pub fn publish(&mut self, status: Status) {
        let track = self
            .tracks
            .iter()
            .find(|track| track.voices[..track.count as usize].contains(&self.selected.voice))
            .map_or(0, |track| track.idx);
        let model = status.consumer.as_ref().and_then(model);
        let display = DisplaySnapshot {
            track,
            voice: self.selected.voice.0,
            section: self.selected.section,
            lane: self.selected.lane,
            usb_connected: self.usb_connected,
            playhead: model
                .as_ref()
                .and_then(|model| playhead(model, status.activity)),
            lanes: status.lanes,
            model,
        };
        if self.last_published != Some(display) {
            self.last_published = Some(display);
            self.writer.write(display);
        }
    }

    pub fn handle(
        &mut self,
        event: UiEvent,
        snapshot: Option<ConsumerSnapshot>,
    ) -> Vec<Input, MAX_VOICES> {
        let mut updates = Vec::new();
        match event {
            UiEvent::Slider { index, value } => {
                let Some(slot_index) = (index as usize).checked_sub(0).filter(|i| *i < 4) else {
                    return updates;
                };
                let alternate = self.encoder_held;
                // Moving a slider while the encoder is held edits the
                // alternate bank; releasing the encoder must not also cycle
                // sections.
                if self.encoder_held {
                    self.encoder_used = true;
                }
                let control = slider_address(slot_index, alternate);
                let target = snapshot.as_ref().and_then(|snapshot| {
                    snapshot.controls.get(control as usize).copied().flatten()
                });
                // Discrete selectors (the quantizer's root/scale/bank) jump to
                // the slider position; pickup only makes sense for continuous
                // parameters, where it prevents a jump.
                let bypass_pickup = snapshot.as_ref().is_some_and(|snapshot| {
                    matches!(snapshot.kind, Kind::Quantizer) || snapshot.turing.is_some()
                });
                if !self.accept_slider(slot_index, alternate, value, target, bypass_pickup) {
                    return updates;
                }
                updates
                    .push(Input::ControlUpdate {
                        voice: self.selected.voice,
                        slot: self.selected.slot(),
                        control,
                        value: value as f32 / u16::MAX as f32,
                    })
                    .ok();
            }
            UiEvent::Encoder { increment } => {
                // Wrapping is a UI concern: core only ever receives an
                // absolute mode index.
                let axis = if self.encoder_held {
                    ModeAxis::Secondary
                } else {
                    ModeAxis::Main
                };
                let index = match axis {
                    ModeAxis::Main => 0,
                    ModeAxis::Secondary => 1,
                };
                // A turn while the encoder is held was used for the secondary
                // axis, so releasing the encoder must not also cycle sections.
                if self.encoder_held {
                    self.encoder_used = true;
                }
                let count = snapshot
                    .as_ref()
                    .map_or(0, |snapshot| snapshot.mode_counts[index]);
                if count > 0 {
                    let current = snapshot
                        .as_ref()
                        .map_or(0, |snapshot| snapshot.modes[index]);
                    let next = if increment {
                        (current + 1) % count
                    } else {
                        (current + count - 1) % count
                    };
                    updates
                        .push(Input::ModeSet {
                            voice: self.selected.voice,
                            slot: self.selected.slot(),
                            axis,
                            index: next,
                        })
                        .ok();
                }
            }
            UiEvent::EncoderClick { pressed } => {
                if pressed {
                    self.encoder_held = true;
                    self.encoder_used = false;
                    self.lane_buttons = 0;
                } else {
                    self.encoder_held = false;
                    self.armed_buttons = 0;
                    if !self.encoder_used {
                        self.cycle_section();
                    }
                }
            }
            UiEvent::Button {
                index: crate::ui::SHIFT_BUTTON_INDEX,
                pressed,
            } => {
                self.shift_held = pressed;
            }
            UiEvent::Button { index, pressed } if index < 4 => {
                let mask = 1 << index;
                if pressed {
                    if self.encoder_held {
                        self.captured_buttons |= mask;
                        self.armed_buttons |= mask;
                        self.encoder_used = true;
                    } else {
                        self.lane_buttons |= mask;
                    }
                } else {
                    let captured = self.captured_buttons & mask != 0;
                    let armed = self.armed_buttons & mask != 0;
                    let lane = self.lane_buttons & mask != 0;
                    self.captured_buttons &= !mask;
                    self.armed_buttons &= !mask;
                    self.lane_buttons &= !mask;
                    if armed && self.encoder_held {
                        if let Some(track) = self.tracks.get(index as usize)
                            && let Some(&voice) = track.voices[..track.count as usize].first()
                        {
                            self.select_voice(voice);
                        }
                    } else if lane && !captured && !self.encoder_held {
                        self.select_lane(index);
                    }
                }
            }
            UiEvent::UsbConnection { connected } => {
                self.usb_connected = connected;
            }
            _ => {}
        }
        updates
    }

    fn cycle_section(&mut self) {
        self.select_section(self.selected.section.next());
    }

    /// One mutator per selection axis.
    ///
    /// A gesture states only what it changes; the other axes are carried over
    /// here instead of at every call site, so a new gesture cannot silently
    /// reset a field it never meant to touch.
    fn select_voice(&mut self, voice: VoiceId) {
        self.select(Selection {
            voice,
            ..self.selected
        });
    }

    fn select_section(&mut self, section: Section) {
        self.select(Selection {
            section,
            ..self.selected
        });
    }

    fn select_lane(&mut self, lane: u8) {
        if lane >= LANES_PER_SECTION {
            return;
        }
        self.select(Selection {
            lane,
            ..self.selected
        });
    }

    /// Adopt a gesture's selection. Invalid selections are ignored.
    fn select(&mut self, selection: Selection) {
        if self.selected == selection {
            return;
        }
        self.selected = selection;
        self.reset_pickup();
    }

    fn accept_slider(
        &mut self,
        index: usize,
        alternate: bool,
        value: u16,
        target: Option<f32>,
        bypass: bool,
    ) -> bool {
        let bank = alternate as usize;
        let previous = self.sliders[index].replace(value);
        if bypass || (alternate && index != 1) || target.is_none() {
            self.picked_up[index][bank] = true;
            return true;
        }
        // Compare in the consumer's 7-bit domain: the stored setting is a u8,
        // so a u16 round-trip re-arms pickup on a one-count difference.
        let target = crate::core::to_u8(target.unwrap());
        let value = crate::core::u16_to_u8(value);
        let previous = previous.map(crate::core::u16_to_u8);
        if self.picked_up[index][bank] && previous.is_some_and(|value| value != target) {
            self.picked_up[index][bank] = false;
        }
        if !self.picked_up[index][bank] {
            let reached = value == target
                || previous.is_some_and(|previous| {
                    (previous.min(value)..=previous.max(value)).contains(&target)
                });
            if !reached {
                return false;
            }
            self.picked_up[index][bank] = true;
        }
        true
    }
}

/// Physical control address of one slider in one bank.
///
/// Addresses are a hardware fact, not a consumer parameter: `0..=3` are the
/// four slider strips right to left (P24..P27) and `4..=7` are the same
/// strips with the encoder held. Each consumer declares what its addresses
/// mean, so the UI never needs to know a consumer's layout or mode.
const fn slider_address(index: usize, alternate: bool) -> u8 {
    index as u8 + if alternate { 4 } else { 0 }
}
