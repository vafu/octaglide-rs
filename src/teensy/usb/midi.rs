use crate::midi::MidiBus;
use midi_msg::MidiMsg;
use teensy_usbhost as usbhost;

use super::stats;

/// USB Host MIDI bus implementation.
///
/// The USB host state machine is pumped from the maintenance task every
/// 10 ms. Pumping it per message made the priority-3 dispatcher preempt the
/// core under CV load, so only every fourth message pumps here.
const TASK_EVERY: u8 = 4;

pub struct UsbMidiBus {
    since_task: u8,
}

impl UsbMidiBus {
    pub fn new() -> Self {
        Self { since_task: 0 }
    }
}

impl MidiBus for UsbMidiBus {
    fn poll(&mut self) {
        // TODO(octaglide-task-33): implement USB MIDI RX handling.
        panic!("USB Midi Reading is unsupported yet!")
    }

    fn send(&mut self, msg: &MidiMsg) {
        if !usbhost::midi_connected() {
            log::debug!("USB MIDI not connected; message dropped");
            return;
        }
        let started = stats::now_us();
        usbhost::send_midi_no_task(msg);
        stats::note_send(stats::now_us().wrapping_sub(started));
        self.since_task = self.since_task.saturating_add(1);
        if self.since_task >= TASK_EVERY {
            self.since_task = 0;
            let started = stats::now_us();
            usbhost::task();
            stats::note_task(stats::now_us().wrapping_sub(started));
        }
    }
}
