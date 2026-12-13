use heapless::Vec;
use midi_msg::{Channel, ChannelVoiceMsg, ControlChange, MidiMsg};

use crate::core::{Input, NoteTransition, VoiceId, lane_cc};

const OUTPUT_CHANNELS: [Channel; 4] = [Channel::Ch1, Channel::Ch2, Channel::Ch3, Channel::Ch4];

/// Input channels 1-4 map to voices 0-3; channels 5-8 mirror them.
const fn channel_index(channel: Channel) -> Option<usize> {
    match channel {
        Channel::Ch1 => Some(0),
        Channel::Ch2 => Some(1),
        Channel::Ch3 => Some(2),
        Channel::Ch4 => Some(3),
        Channel::Ch5 => Some(4),
        Channel::Ch6 => Some(5),
        Channel::Ch7 => Some(6),
        Channel::Ch8 => Some(7),
        _ => None,
    }
}

const fn output_channel(voice: VoiceId) -> Option<Channel> {
    let index = voice.0 as usize;
    if index < OUTPUT_CHANNELS.len() {
        Some(OUTPUT_CHANNELS[index])
    } else {
        None
    }
}

/// One semantic output encoded for the wire.
///
/// 14-bit controls are split into two fully framed messages because transports
/// (notably ALSA via midir) only encode the first event of a running-status
/// buffer, silently dropping the LSB half of a `CCHighRes`.
pub struct Encoded {
    pub msb: MidiMsg,
    pub lsb: Option<MidiMsg>,
}

/// No LSB received yet for this controller on this channel.
const NO_LSB: u8 = 0xFF;

#[derive(Debug)]
pub struct MidiController {
    /// Last 7-bit MSB per mapped channel for controllers 0..32.
    msb: [[u8; 32]; 8],
    /// Last 7-bit LSB per mapped channel, `NO_LSB` until one arrives.
    lsb: [[u8; 32]; 8],
}

impl MidiController {
    pub fn new() -> Self {
        Self {
            msb: [[0; 32]; 8],
            lsb: [[NO_LSB; 32]; 8],
        }
    }

    /// Reassembles a 14-bit controller value from its MSB/LSB pair.
    ///
    /// A controller that only ever sends the MSB keeps its full 7-bit range,
    /// so a plain knob still reaches 1.0 rather than 127/128.
    fn control_value(&mut self, channel: usize, control: u8, raw: u8) -> (u8, f32) {
        if control < 32 {
            self.msb[channel][control as usize] = raw;
            let lsb = self.lsb[channel][control as usize];
            let value = if lsb == NO_LSB {
                raw as f32 / 127.0
            } else {
                (((raw as u16) << 7) | lsb as u16) as f32 / 16383.0
            };
            (control, value)
        } else if control < 64 {
            let base = control - 32;
            self.lsb[channel][base as usize] = raw;
            let msb = self.msb[channel][base as usize];
            let value = (((msb as u16) << 7) | raw as u16) as f32 / 16383.0;
            (base, value)
        } else {
            (control, raw as f32 / 127.0)
        }
    }

    pub fn translate(&mut self, msg: &MidiMsg) -> Option<Vec<Input, 4>> {
        let (channel, voice_msg) = match msg {
            MidiMsg::ChannelVoice { channel, msg }
            | MidiMsg::RunningChannelVoice { channel, msg } => (*channel, msg),
            _ => return None,
        };
        // Unmapped channels (9-16) still parse, they just address no voice.
        let Some(channel_slot) = channel_index(channel) else {
            return Some(Vec::new());
        };
        let voice = VoiceId((channel_slot % OUTPUT_CHANNELS.len()) as u8);
        let mut out = Vec::new();
        {
            let input = match voice_msg {
                ChannelVoiceMsg::NoteOn { note, velocity } => Input::Note(if *velocity == 0 {
                    NoteTransition::release(voice, *note, 0)
                } else {
                    NoteTransition::press(voice, *note, *velocity)
                }),
                ChannelVoiceMsg::NoteOff { note, velocity } => {
                    Input::Note(NoteTransition::release(voice, *note, *velocity))
                }
                ChannelVoiceMsg::ControlChange {
                    control: ControlChange::CC { control, value },
                } => {
                    let (cc, value) = self.control_value(channel_slot, *control, *value);
                    Input::Control { voice, cc, value }
                }
                ChannelVoiceMsg::PitchBend { bend } => Input::PitchBend {
                    voice,
                    value: (*bend as f32 - 8192.0) / 8191.0,
                },
                // LSB halves and semantic CC variants stay raw for now.
                _ => return None,
            };
            out.push(input).ok();
        }
        Some(out)
    }

    pub fn encode(&self, output: crate::core::VoiceOutput) -> Option<Encoded> {
        let channel = output_channel;
        match output {
            crate::core::VoiceOutput::NoteOn {
                voice,
                note,
                velocity,
            } => Some(Encoded {
                msb: MidiMsg::ChannelVoice {
                    channel: channel(voice)?,
                    msg: ChannelVoiceMsg::NoteOn { note, velocity },
                },
                lsb: None,
            }),
            crate::core::VoiceOutput::NoteOff {
                voice,
                note,
                velocity,
            } => Some(Encoded {
                msb: MidiMsg::ChannelVoice {
                    channel: channel(voice)?,
                    msg: ChannelVoiceMsg::NoteOff { note, velocity },
                },
                lsb: None,
            }),
            crate::core::VoiceOutput::PitchBend { voice, amount } => {
                let bend = (8192.0 + amount.clamp(-1.0, 1.0) * 8191.0).clamp(0.0, 16383.0) as u16;
                Some(Encoded {
                    msb: MidiMsg::ChannelVoice {
                        channel: channel(voice)?,
                        msg: ChannelVoiceMsg::PitchBend { bend },
                    },
                    lsb: None,
                })
            }
            crate::core::VoiceOutput::Control { voice, lane, value } => {
                // Lane output uses the same CC the lane owns as input, so the
                // wire and the core routing table cannot drift.
                let control = lane_cc(lane)?;
                let channel = channel(voice)?;
                // 14-bit value split into a 7-bit MSB (the CC number itself)
                // and a 7-bit LSB on the paired controller (control + 32).
                let value = libm::roundf(value.clamp(0.0, 1.0) * 16383.0) as u16;
                Some(Encoded {
                    msb: MidiMsg::ChannelVoice {
                        channel,
                        msg: ChannelVoiceMsg::ControlChange {
                            control: ControlChange::CC {
                                control,
                                value: (value >> 7) as u8,
                            },
                        },
                    },
                    lsb: Some(MidiMsg::ChannelVoice {
                        channel,
                        msg: ChannelVoiceMsg::ControlChange {
                            control: ControlChange::CC {
                                control: control + 32,
                                value: (value & 0x7f) as u8,
                            },
                        },
                    }),
                })
            }
        }
    }
}
