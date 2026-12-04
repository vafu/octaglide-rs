//! MIDI input: attaches to a named port and decodes control changes.

use midi_msg::{ChannelVoiceMsg, MidiMsg};
use midir::{MidiInput, MidiInputConnection};


/// A decoded control change on a specific channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlChange {
    pub channel: u8,
    pub control: u8,
    /// 0-16383 for high-resolution mod-lane CC, 0-127 otherwise.
    pub value: u16,
}

/// Decodes one raw MIDI message, returning any control changes it carries.
pub fn decode_control_changes(bytes: &[u8]) -> Vec<ControlChange> {
    decode_messages(bytes)
        .into_iter()
        .filter_map(|msg| match msg {
            MidiMsg::ChannelVoice { channel, msg } => match msg {
                // Decode each CC byte as-is. 14-bit pairing of an MSB and its
                // LSB (control + 32) happens in `CcFilter`, because transports
                // deliver the two halves as separate messages.
                ChannelVoiceMsg::ControlChange {
                    control: midi_msg::ControlChange::CC { control, value },
                } => Some(ControlChange {
                    channel: channel as u8,
                    control,
                    value: value as u16,
                }),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Decodes every complete MIDI message in `bytes`, dropping unparseable tails.
pub fn decode_messages(bytes: &[u8]) -> Vec<MidiMsg> {
    let mut context = midi_msg::ReceiverContext::new();
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        match MidiMsg::from_midi_with_context(rest, &mut context) {
            Ok((msg, len)) => {
                out.push(msg);
                rest = &rest[len..];
            }
            Err(_) => break,
        }
    }
    out
}

/// One terminal line per message, e.g. `ch 1 CC 3 = 42`.
pub fn describe(msg: &MidiMsg) -> String {
    match msg {
        MidiMsg::ChannelVoice { channel, msg } => {
            let channel = *channel as u8 + 1;
            match msg {
                ChannelVoiceMsg::NoteOn { note, velocity } => {
                    format!("ch {channel} note on  {note} vel {velocity}")
                }
                ChannelVoiceMsg::NoteOff { note, velocity } => {
                    format!("ch {channel} note off {note} vel {velocity}")
                }
                ChannelVoiceMsg::ControlChange { control } => {
                    match control {
                        midi_msg::ControlChange::CC { control, value } => {
                            format!("ch {channel} CC {control} = {value}")
                        }
                        other => format!("ch {channel} {other:?}"),
                    }
                }
                other => format!("ch {channel} {other:?}"),
            }
        }
        other => format!("{other:?}"),
    }
}

/// Opens a connection to the first input port whose name matches `port`.
///
/// Returns the connection (kept alive by the caller) and the port's name.
pub fn open<F>(port: &str, callback: F) -> Result<(MidiInputConnection<()>, String), String>
where
    F: FnMut(u64, &[u8], &mut ()) + Send + 'static,
{
    let input = MidiInput::new("midi-scope").map_err(|error| error.to_string())?;
    let ports = input.ports();
    let (index, name) = ports
        .iter()
        .enumerate()
        .find_map(|(index, candidate)| {
            let name = input.port_name(candidate).ok()?;
            name.contains(port).then_some((index, name))
        })
        .ok_or_else(|| {
            let available: Vec<String> = ports
                .iter()
                .filter_map(|candidate| input.port_name(candidate).ok())
                .collect();
            format!("no MIDI input port matching '{port}'; available: {available:?}")
        })?;
    let connection = input
        .connect(
            &ports[index],
            "midi-scope-read",
            callback,
            (),
        )
        .map_err(|error| error.to_string())?;
    Ok((connection, name))
}

/// Filters control changes and forwards matches into ring A.
///
/// Runs on the MIDI callback thread and never blocks or allocates.
pub struct CcFilter {
    pub cc: u8,
    pub channel: u8,
    /// Last MSB seen for the paired control (0-127).
    msb: Option<u8>,
    /// Last LSB seen for the paired control (cc + 32, 0-127).
    lsb: Option<u8>,
    last: Option<u16>,
}

impl CcFilter {
    pub fn new(cc: u8, channel: u8) -> Self {
        Self {
            cc,
            channel,
            msb: None,
            lsb: None,
            last: None,
        }
    }

    /// Classifies a matching MSB or LSB change, pairing them into a 14-bit
    /// value. Either half updates the held value, so an LSB-only change still
    /// produces a new point.
    ///
    /// Deduplication lives on the producer side: a source that re-sends the
    /// same value is a source bug worth seeing, so the point is still
    /// published, just marked.
    pub fn classify(&mut self, change: &ControlChange) -> Option<crate::acq::DataPoint> {
        if change.channel != self.channel {
            return None;
        }
        let lsb_cc = self.cc.wrapping_add(32);
        match change.control {
            c if c == self.cc => self.msb = Some(change.value as u8),
            c if c == lsb_cc => self.lsb = Some(change.value as u8),
            _ => return None,
        }
        let msb = self.msb.unwrap_or(0) as u16;
        let lsb = self.lsb.unwrap_or(0) as u16;
        let value = (msb << 7) | lsb;
        let is_duplicate = self.last == Some(value);
        self.last = Some(value);
        Some(crate::acq::DataPoint {
            value: value as f32,
            is_duplicate,
            is_real: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cc(control: u8, value: u8) -> ControlChange {
        ControlChange { channel: 0, control, value: value as u16 }
    }

    #[test]
    fn decodes_plain_control_change() {
        // 0xB0 CC 3 = 42 (the MSB byte).
        let changes = decode_control_changes(&[0xB0, 0x03, 0x2A]);
        assert_eq!(changes, vec![ControlChange { channel: 0, control: 3, value: 42 }]);
    }

    #[test]
    fn decodes_control_change_on_a_later_channel() {
        let changes = decode_control_changes(&[0xB3, 0x04, 0x7F]);
        assert_eq!(changes[0].channel, 3);
        assert_eq!(changes[0].control, 4);
        assert_eq!(changes[0].value, 127);
    }

    #[test]
    fn decodes_multiple_messages_in_one_buffer() {
        let changes = decode_control_changes(&[0xB0, 0x03, 0x01, 0xB0, 0x23, 0x02]);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[1].control, 35);
        assert_eq!(changes[1].value, 2);
    }

    #[test]
    fn describes_control_change_for_the_terminal() {
        let messages = decode_messages(&[0xB0, 0x03, 0x2A]);
        assert_eq!(describe(&messages[0]), "ch 1 CC 3 = 42");
    }

    #[test]
    fn describes_notes_for_the_terminal() {
        let messages = decode_messages(&[0x91, 0x3C, 0x64]);
        assert_eq!(describe(&messages[0]), "ch 2 note on  60 vel 100");
    }

    #[test]
    fn ignores_notes() {
        let changes = decode_control_changes(&[0x90, 0x3C, 0x64]);
        assert!(changes.is_empty());
    }

    #[test]
    fn msb_then_lsb_pairs_into_14_bit() {
        let mut filter = CcFilter::new(3, 0);
        // MSB 21 -> emits (21<<7)=2688 with LSB still 0.
        let msb = filter.classify(&cc(3, 21)).unwrap();
        assert_eq!(msb.value, 21.0 * 128.0);
        // LSB 85 -> 21*128+85 = 2773.
        let lsb = filter.classify(&cc(35, 85)).unwrap();
        assert_eq!(lsb.value, 2773.0);
        assert!(!lsb.is_duplicate, "LSB change is a new value");
    }

    #[test]
    fn lsb_before_msb_still_pairs() {
        let mut filter = CcFilter::new(3, 0);
        let lsb = filter.classify(&cc(35, 85)).unwrap();
        assert_eq!(lsb.value, 85.0);
        let msb = filter.classify(&cc(3, 21)).unwrap();
        assert_eq!(msb.value, 2773.0);
    }

    #[test]
    fn filter_ignores_other_controllers() {
        let mut filter = CcFilter::new(3, 0);
        assert_eq!(filter.classify(&cc(4, 10)), None);
        assert_eq!(filter.classify(&cc(36, 10)), None);
    }

    #[test]
    fn filter_ignores_other_channels() {
        let mut filter = CcFilter::new(3, 0);
        let change = ControlChange { channel: 1, control: 3, value: 10 };
        assert_eq!(filter.classify(&change), None);
    }

    #[test]
    fn repeated_value_is_flagged() {
        let mut filter = CcFilter::new(3, 0);
        filter.classify(&cc(3, 10));
        let again = filter.classify(&cc(3, 10)).unwrap();
        assert!(again.is_duplicate);
        assert!(again.is_real);
    }

    #[test]
    fn changed_value_clears_the_duplicate_state() {
        let mut filter = CcFilter::new(3, 0);
        filter.classify(&cc(3, 10));
        filter.classify(&cc(3, 10));
        assert!(!filter.classify(&cc(3, 11)).unwrap().is_duplicate);
        assert!(filter.classify(&cc(3, 11)).unwrap().is_duplicate);
    }

    #[test]
    fn other_controller_does_not_reset_dedupe() {
        let mut filter = CcFilter::new(3, 0);
        filter.classify(&cc(3, 10));
        assert_eq!(filter.classify(&cc(4, 10)), None);
        assert!(filter.classify(&cc(3, 10)).unwrap().is_duplicate);
    }
}
