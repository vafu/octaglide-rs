use heapless::Vec;

use crate::{
    core::{ConsumerSnapshot, Input, Kind, MAX_VOICES, ModeAxis, Status, VoiceId},
    ui::{DisplaySnapshot, MiniState, Selection, UiWriter},
};

use super::section::Section;
use super::selection::LANES_PER_SECTION;
use super::snapshot::{mini_state, model, playhead};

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
    selected: Selection,
    encoder_held: bool,
    /// Shift is held, for gestures that use it as a modifier.
    shift_held: bool,
    /// Modifiers held when each lane button went down: bit0 encoder, bit1
    /// shift. The chord is decided at press, so releasing a modifier first
    /// does not cancel it.
    pressed_with: [u8; 4],
    sliders: [Option<u16>; 4],
    picked_up: [[bool; 2]; 4],
    usb_connected: bool,
    last_published: Option<DisplaySnapshot>,
}

impl Controller {
    pub fn new(writer: UiWriter) -> Self {
        Self {
            writer,
            selected: Selection::default(),
            encoder_held: false,
            shift_held: false,
            pressed_with: [0; 4],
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

    /// Publishes the selected consumer plus the four lanes of its section.
    pub fn publish(&mut self, status: Status, lanes: [Option<ConsumerSnapshot>; 4]) {
        let model = status.consumer.as_ref().and_then(model);
        let minis = [
            lanes[0].as_ref().map_or(MiniState::Empty, mini_state),
            lanes[1].as_ref().map_or(MiniState::Empty, mini_state),
            lanes[2].as_ref().map_or(MiniState::Empty, mini_state),
            lanes[3].as_ref().map_or(MiniState::Empty, mini_state),
        ];
        // A slider is waiting while its bank has not picked up the stored value.
        let bank = self.shift_held as usize;
        let pickup = (0..4).fold(0u8, |mask, index| {
            if self.picked_up[index][bank] {
                mask
            } else {
                mask | (1 << index)
            }
        });
        let display = DisplaySnapshot {
            voice: self.selected.voice.0,
            section: self.selected.section,
            lane: self.selected.lane,
            usb_connected: self.usb_connected,
            playhead: model
                .as_ref()
                .and_then(|model| playhead(model, status.activity)),
            lanes: status.lanes,
            minis,
            pickup,
            bpm: status.bpm,
            sync: status
                .consumer
                .as_ref()
                .is_some_and(|consumer| consumer.toggles[0]),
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
                // The alternate bank is reached by holding shift.
                let alternate = self.shift_held;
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
                // Shift plus rotation is unassigned for now.
                if self.shift_held {
                    return updates;
                }
                // Wrapping is a UI concern: core only ever receives an
                // absolute mode index. A plain turn styles the trigger; a
                // turn while the encoder is held picks the mode.
                let axis = if self.encoder_held {
                    ModeAxis::Main
                } else {
                    ModeAxis::Secondary
                };
                let index = match axis {
                    ModeAxis::Main => 0,
                    ModeAxis::Secondary => 1,
                };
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
                // Clicking alone does nothing; it is only a modifier.
                self.encoder_held = pressed;
            }
            UiEvent::Button {
                index: crate::ui::SHIFT_BUTTON_INDEX,
                pressed,
            } => {
                self.shift_held = pressed;
            }
            UiEvent::Button { index, pressed } if index < 4 => {
                let slot = index as usize;
                if pressed {
                    let modifiers = self.encoder_held as u8 | ((self.shift_held as u8) << 1);
                    self.pressed_with[slot] = modifiers;
                } else {
                    let modifiers = core::mem::take(&mut self.pressed_with[slot]);
                    match modifiers {
                        0b01 => {
                            if let Some(consumer) = snapshot.as_ref() {
                                let on = !consumer
                                    .toggles
                                    .get(slot)
                                    .copied()
                                    .unwrap_or(false);
                                updates
                                    .push(Input::Toggle {
                                        voice: self.selected.voice,
                                        slot: self.selected.slot(),
                                        index,
                                        on,
                                    })
                                    .ok();
                            }
                        }
                        0b10 => self.select_voice(VoiceId(index)),
                        0b11 => self.select_section(Section::from_index(index)),
                        _ => self.select_lane(index),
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
