//! Messages leaving the semantic voice layer.

use midi_msg::MidiMsg;
use rtic_sync::channel::{Receiver, Sender};

use crate::core::VoiceOutput;

/// Counts output-queue saturation without spamming the log at CV rates.
pub fn note_full() {
    use core::sync::atomic::{AtomicU32, Ordering};
    static FULL: AtomicU32 = AtomicU32::new(0);
    let count = FULL.fetch_add(1, Ordering::Relaxed) + 1;
    if count % 250 == 1 {
        log::warn!("output queue full ({count} waits)");
    }
}

pub const OUTPUT_CHANNEL_CAPACITY: usize = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum OutputMessage {
    Semantic(VoiceOutput),
    Raw(MidiMsg),
}

pub type OutputSender = Sender<'static, OutputMessage, OUTPUT_CHANNEL_CAPACITY>;
pub type OutputReceiver = Receiver<'static, OutputMessage, OUTPUT_CHANNEL_CAPACITY>;
