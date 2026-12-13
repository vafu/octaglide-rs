//! Persisted consumer state: a versioned, fixed-size snapshot.
//!
//! Only the inputs that define a consumer are stored: its kind tag, the eight
//! physical controls, the two mode axes, and the four toggles. Derived caches
//! are rebuilt on restore.

use super::{
    Controllable, Core, Kind, MAX_VOICES, ModeAxis, SLOT_COUNT, Slot, Switchable, VoiceId, from_u8,
    to_u8,
};

pub const STATE_VERSION: u8 = 1;
const SLOT_BYTES: usize = 12;
const CONTROLS: usize = 8;

/// Encoded state size, excluding the store's own header.
pub const STATE_BYTES: usize = 1 + MAX_VOICES * SLOT_COUNT as usize * SLOT_BYTES;

/// CRC-32 (IEEE), bitwise so it needs no table and no allocator.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= *byte as u32;
        let mut bit = 0;
        while bit < 8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            bit += 1;
        }
    }
    !crc
}

fn kind_tag(kind: Kind) -> u8 {
    match kind {
        Kind::Noop => 0,
        Kind::Quantizer => 1,
        Kind::Octave => 2,
        Kind::Glider => 3,
        Kind::ModLane { lane } => 4 + lane,
    }
}

fn kind_from_tag(tag: u8) -> Option<Kind> {
    Some(match tag {
        0 => Kind::Noop,
        1 => Kind::Quantizer,
        2 => Kind::Octave,
        3 => Kind::Glider,
        4..=7 => Kind::ModLane { lane: tag - 4 },
        _ => return None,
    })
}

impl Core {
    /// Encodes every consumer's inputs into `out`; returns the length written.
    pub fn save_state(&self, out: &mut [u8]) -> Option<usize> {
        if out.len() < STATE_BYTES {
            return None;
        }
        out[0] = STATE_VERSION;
        let mut at = 1;
        for voice in 0..MAX_VOICES {
            for slot in 0..SLOT_COUNT {
                let snapshot = self.snapshot(VoiceId(voice as u8), Slot(slot))?;
                out[at] = kind_tag(snapshot.kind);
                at += 1;
                for address in 0..CONTROLS {
                    out[at] = to_u8(snapshot.controls[address].unwrap_or(0.0));
                    at += 1;
                }
                out[at] = snapshot.modes[0];
                out[at + 1] = snapshot.modes[1];
                at += 2;
                let mut toggles = 0u8;
                for (index, on) in snapshot.toggles.iter().enumerate() {
                    if *on {
                        toggles |= 1 << index;
                    }
                }
                out[at] = toggles;
                at += 1;
            }
        }
        Some(at)
    }

    /// Applies an encoded state, skipping slots whose kind has changed.
    pub fn restore_state(&mut self, data: &[u8]) -> bool {
        if data.len() < STATE_BYTES || data[0] != STATE_VERSION {
            return false;
        }
        let mut at = 1;
        for voice_index in 0..MAX_VOICES {
            for slot_index in 0..SLOT_COUNT {
                let tag = data[at];
                let controls = &data[at + 1..at + 1 + CONTROLS];
                let modes = [data[at + 9], data[at + 10]];
                let toggles = data[at + 11];
                at += SLOT_BYTES;

                let Some(kind) = kind_from_tag(tag) else {
                    continue;
                };
                let Some(voice) = self.voices.get_mut(voice_index) else {
                    continue;
                };
                let Some(consumer) = voice.slots.get_mut(slot_index as usize) else {
                    continue;
                };
                if consumer.kind() != kind {
                    continue;
                }
                for (address, value) in controls.iter().enumerate() {
                    consumer.set_control(address as u8, from_u8(*value));
                }
                consumer.set_mode(ModeAxis::Main, modes[0]);
                consumer.set_mode(ModeAxis::Secondary, modes[1]);
                for index in 0..4 {
                    consumer.set_toggle(index, toggles & (1 << index) != 0);
                }
            }
        }
        // Contents may have changed mode/bank; re-resolve the scale catalog.
        for voice in self.voices.iter_mut() {
            voice.refresh_all_scales(&self.scales);
        }
        true
    }
}
