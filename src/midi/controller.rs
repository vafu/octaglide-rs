use heapless::Vec;
use midi_msg::{Channel, ChannelVoiceMsg, ControlChange, MidiMsg, SystemRealTimeMsg};

use crate::core::{ClockKind, ClockShared, Input, NoteTransition, VoiceId, lane_cc, set_tick_ms, lane_hires, set_lane_hires};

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

#[derive(Debug)]
pub struct MidiController {
    clock: Option<&'static ClockShared>,
}

impl MidiController {
    pub fn new() -> Self {
        Self { clock: None }
    }

    /// A controller that folds clock bytes into the shared clock instead of
    /// sending one event per tick through the app queue.
    pub fn with_clock(clock: &'static ClockShared) -> Self {
        Self { clock: Some(clock) }
    }

    pub fn translate(&self, msg: &MidiMsg, at_ms: u32) -> Option<Vec<Input, 4>> {
        // Temporary hi-res toggle: CC 118 on channel 16.
        if let MidiMsg::ChannelVoice {
            channel: Channel::Ch16,
            msg:
                ChannelVoiceMsg::ControlChange {
                    control: ControlChange::CC {
                        control: 118,
                        value,
                    },
                },
        } = msg
        {
            let on = *value >= 64;
            set_lane_hires(on);
            log::warn!("lane hi-res {}", if on { "on" } else { "off" });
            return Some(Vec::new());
        }

        // Temporary tuning hook: CC 119 on channel 16 sets the core tick,
        // 0 => 1 ms and 127 => 50 ms. Consumed, never echoed.
        if let MidiMsg::ChannelVoice {
            channel: Channel::Ch16,
            msg:
                ChannelVoiceMsg::ControlChange {
                    control: ControlChange::CC {
                        control: 119,
                        value,
                    },
                },
        } = msg
        {
            let ms = 1 + (*value as u32 * 49 / 127);
            set_tick_ms(ms);
            log::warn!("tick period set to {ms} ms");
            return Some(Vec::new());
        }

        // Clock and transport are consumed here, never echoed to the output.
        if let MidiMsg::SystemRealTime { msg } = msg {
            let kind = match msg {
                SystemRealTimeMsg::TimingClock => ClockKind::Tick,
                SystemRealTimeMsg::Start => ClockKind::Start,
                SystemRealTimeMsg::Continue => ClockKind::Continue,
                SystemRealTimeMsg::Stop => ClockKind::Stop,
                _ => return None,
            };
            if let Some(clock) = self.clock {
                match kind {
                    ClockKind::Tick => clock.tick(),
                    ClockKind::Start => clock.start(),
                    ClockKind::Continue => clock.continue_(),
                    ClockKind::Stop => clock.stop(),
                }
                return Some(Vec::new());
            }
            let mut out = Vec::new();
            if out.push(Input::Clock { kind, at_ms }).is_err() {
                log::warn!("input vector overflow (clock)");
            }
            return Some(out);
        }
        let (channel, voice_msg) = match msg {
            MidiMsg::ChannelVoice { channel, msg }
            | MidiMsg::RunningChannelVoice { channel, msg } => (*channel, msg),
            _ => return None,
        };
        let index = channel_index(channel)?;
        let voice = VoiceId((index % OUTPUT_CHANNELS.len()) as u8);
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
            if out.push(input).is_err() {
                log::warn!("input vector overflow");
            }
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
            crate::core::VoiceOutput::Control { voice, lane, value, resolution } => {
                // Lane output uses the same CC the lane owns as input, so the
                // wire and the core routing table cannot drift.
                let control = lane_cc(lane)?;
                let channel = channel(voice)?;
                if lane_hires() || resolution == crate::core::Resolution::HighRes {
                    let value = libm::roundf(value.clamp(0.0, 1.0) * 16383.0) as u16;
                    return Some(Encoded {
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
                    });
                }
                // 7-bit CC: one message per lane update.
                let value = libm::roundf(value.clamp(0.0, 1.0) * 127.0) as u8;
                Some(Encoded {
                    msb: MidiMsg::ChannelVoice {
                        channel,
                        msg: ChannelVoiceMsg::ControlChange {
                            control: ControlChange::CC { control, value },
                        },
                    },
                    lsb: None,
                })
            }
        }
    }
}
