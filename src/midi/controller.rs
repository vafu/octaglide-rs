use heapless::Vec;
use midi_msg::{Channel, ChannelVoiceMsg, ControlChange, MidiMsg};

use crate::core::{Input, NoteKind, NoteTransition, VoiceId, lane_cc};

const CHANNEL_ROUTES: [(Channel, VoiceId); 8] = [
    (Channel::Ch1, VoiceId(0)),
    (Channel::Ch2, VoiceId(1)),
    (Channel::Ch3, VoiceId(2)),
    (Channel::Ch4, VoiceId(3)),
    (Channel::Ch5, VoiceId(0)),
    (Channel::Ch6, VoiceId(1)),
    (Channel::Ch7, VoiceId(2)),
    (Channel::Ch8, VoiceId(3)),
];

const OUTPUT_CHANNELS: [Channel; 4] = [Channel::Ch1, Channel::Ch2, Channel::Ch3, Channel::Ch4];

/// One semantic output encoded for the wire.
///
/// 14-bit controls are split into two fully framed messages because transports
/// (notably ALSA via midir) only encode the first event of a running-status
/// buffer, silently dropping the LSB half of a `CCHighRes`.
pub struct Encoded {
    pub msb: MidiMsg,
    pub lsb: Option<MidiMsg>,
}

#[derive(Debug)]
pub struct MidiController;

impl MidiController {
    pub fn new() -> Self {
        Self
    }

    pub fn translate(&self, msg: &MidiMsg) -> Option<Vec<Input, 4>> {
        let (channel, voice_msg) = match msg {
            MidiMsg::ChannelVoice { channel, msg }
            | MidiMsg::RunningChannelVoice { channel, msg } => (*channel, msg),
            _ => return None,
        };
        let voices = CHANNEL_ROUTES
            .iter()
            .filter(|(candidate, _)| *candidate == channel)
            .map(|(_, voice)| *voice);
        let mut out = Vec::new();
        for voice in voices {
            let input = match voice_msg {
                ChannelVoiceMsg::NoteOn { note, velocity } => Input::Note(NoteTransition {
                    voice,
                    kind: if *velocity == 0 {
                        NoteKind::Release
                    } else {
                        NoteKind::Press
                    },
                    note: *note,
                    detune_cents: 0,
                    velocity: *velocity,
                    previous_top: None,
                    was_top: false,
                    new_top: None,
                    any_held: false,
                }),
                ChannelVoiceMsg::NoteOff { note, velocity } => Input::Note(NoteTransition {
                    voice,
                    kind: NoteKind::Release,
                    note: *note,
                    detune_cents: 0,
                    velocity: *velocity,
                    previous_top: None,
                    was_top: false,
                    new_top: None,
                    any_held: false,
                }),
                ChannelVoiceMsg::ControlChange {
                    control: ControlChange::CC { control, value },
                } => Input::Control {
                    voice,
                    cc: *control,
                    value: *value as f32 / 127.0,
                },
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
        let channel = |voice: VoiceId| OUTPUT_CHANNELS.get(voice.0 as usize).copied();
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
