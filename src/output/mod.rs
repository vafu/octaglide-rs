//! Messages leaving the semantic voice layer.

use midi_msg::MidiMsg;
use rtic_sync::channel::{Receiver, Sender};

use crate::core::VoiceOutput;

/// Counts output-queue saturation without spamming the log at CV rates.
static FULL: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

pub fn note_full() {
    use core::sync::atomic::Ordering;
    let count = FULL.fetch_add(1, Ordering::Relaxed) + 1;
    if count % 250 == 1 {
        log::warn!("output queue full ({count} waits)");
    }
}

pub fn full_count() -> u32 {
    FULL.load(core::sync::atomic::Ordering::Relaxed)
}

pub const OUTPUT_CHANNEL_CAPACITY: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum OutputMessage {
    Semantic(VoiceOutput),
    Raw(MidiMsg),
}

pub type OutputSender = Sender<'static, OutputMessage, OUTPUT_CHANNEL_CAPACITY>;
pub type OutputReceiver = Receiver<'static, OutputMessage, OUTPUT_CHANNEL_CAPACITY>;
