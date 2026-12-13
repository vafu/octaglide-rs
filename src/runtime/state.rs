//! Power-safe persisted state over a two-slot store.

use crate::core::{Core, STATE_BYTES, crc32};

/// Raw storage: two equal slots, each large enough for a header and payload.
pub trait StateStore {
    fn read(&self, slot: u8, out: &mut [u8]) -> Option<usize>;
    fn write(&self, slot: u8, data: &[u8]) -> bool;
}

pub const SLOT_SIZE: usize = 1024;
const HEADER: usize = 16;
const MAGIC: u32 = 0x4F43_5453; // "OCTS"
const SAVE_DEBOUNCE_MS: u32 = 2000;

/// Owns the two-slot persistence policy.
///
/// A save always writes the *inactive* slot and only then becomes active, so a
/// power cut mid-write leaves the previous state intact.
pub struct Persist {
    store: &'static dyn StateStore,
    active: u8,
    seq: u32,
    last: [u8; STATE_BYTES],
    dirty_since: Option<u32>,
}

impl Persist {
    pub fn new(store: &'static dyn StateStore, core: &mut Core) -> Self {
        let mut best: Option<(u32, u8, [u8; STATE_BYTES])> = None;
        for slot in 0..2u8 {
            let mut buf = [0u8; SLOT_SIZE];
            if store.read(slot, &mut buf).is_none() {
                continue;
            }
            let Some((seq, payload)) = decode(&buf) else {
                continue;
            };
            if best.as_ref().is_none_or(|(current, ..)| seq > *current) {
                best = Some((seq, slot, payload));
            }
        }
        match best {
            Some((seq, slot, payload)) => {
                core.restore_state(&payload);
                log::info!("restored state from slot {slot} (seq {seq})");
                Self {
                    store,
                    active: slot,
                    seq,
                    last: payload,
                    dirty_since: None,
                }
            }
            None => Self {
                store,
                active: 0,
                seq: 0,
                last: [0; STATE_BYTES],
                dirty_since: None,
            },
        }
    }

    /// Encodes the current state and saves it after the debounce window.
    pub fn poll(&mut self, core: &Core, now_ms: u32) {
        let mut payload = [0u8; STATE_BYTES];
        let Some(_len) = core.save_state(&mut payload) else {
            return;
        };
        if payload == self.last {
            self.dirty_since = None;
            return;
        }
        let since = *self.dirty_since.get_or_insert(now_ms);
        if now_ms.wrapping_sub(since) < SAVE_DEBOUNCE_MS {
            return;
        }
        let seq = self.seq.wrapping_add(1);
        let mut buf = [0u8; SLOT_SIZE];
        let Some(total) = encode(&payload, seq, &mut buf) else {
            return;
        };
        let target = self.active ^ 1;
        if self.store.write(target, &buf[..total]) {
            self.active = target;
            self.seq = seq;
            self.last = payload;
            self.dirty_since = None;
            log::info!("saved state to slot {target} (seq {seq})");
        }
    }
}

fn encode(payload: &[u8], seq: u32, out: &mut [u8]) -> Option<usize> {
    let total = HEADER + payload.len();
    if out.len() < total {
        return None;
    }
    out[0..4].copy_from_slice(&MAGIC.to_le_bytes());
    out[4..6].copy_from_slice(&(crate::core::STATE_VERSION as u16).to_le_bytes());
    out[6..8].copy_from_slice(&(payload.len() as u16).to_le_bytes());
    out[8..12].copy_from_slice(&seq.to_le_bytes());
    let crc = crc32(payload);
    out[12..16].copy_from_slice(&crc.to_le_bytes());
    out[HEADER..total].copy_from_slice(payload);
    Some(total)
}

fn decode(buf: &[u8]) -> Option<(u32, [u8; STATE_BYTES])> {
    if buf.len() < HEADER {
        return None;
    }
    let magic = u32::from_le_bytes(buf[0..4].try_into().ok()?);
    if magic != MAGIC {
        return None;
    }
    let version = u16::from_le_bytes(buf[4..6].try_into().ok()?);
    if version as u8 != crate::core::STATE_VERSION {
        return None;
    }
    let len = u16::from_le_bytes(buf[6..8].try_into().ok()?) as usize;
    if len != STATE_BYTES || buf.len() < HEADER + len {
        return None;
    }
    let seq = u32::from_le_bytes(buf[8..12].try_into().ok()?);
    let crc = u32::from_le_bytes(buf[12..16].try_into().ok()?);
    let payload = &buf[HEADER..HEADER + len];
    if crc32(payload) != crc {
        return None;
    }
    let mut state = [0u8; STATE_BYTES];
    state.copy_from_slice(payload);
    Some((seq, state))
}
