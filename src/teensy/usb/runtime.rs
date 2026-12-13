use crate::{app::CoreSender, app_event::AppEvent, ui::UiEvent};
use rtic_monotonics::systick::{ExtU32, Systick};
use teensy_usbhost as usbhost;

/// Service enumeration, MIDI and disconnects for the lifetime of the USB host.
/// Only status changes enter Core's queue; retry when the queue is full.
pub async fn run_host(mut sender: CoreSender) -> ! {
    usbhost::init();
    let mut reported = None;
    let mut reported_port = None;
    let mut reported_tx_errors = 0;
    let mut stats_ticks = 0u32;
    loop {
        let started = super::stats::now_us();
        usbhost::task();
        super::stats::note_task(super::stats::now_us().wrapping_sub(started));
        stats_ticks = stats_ticks.wrapping_add(1);
        if stats_ticks >= 200 {
            stats_ticks = 0;
            let (isr, send, task) = super::stats::take();
            log::info!("USB max us: isr {isr}, send {send}, task {task}");
        }
        let tx_errors = usbhost::midi_tx_errors();
        if tx_errors != reported_tx_errors {
            log::error!("MIDI TX errors: {} (was {})", tx_errors, reported_tx_errors);
            reported_tx_errors = tx_errors;
        }
        let port = usbhost::host_port_status();
        // Report stable connection-stage bits, avoiding write-one-to-clear flags.
        let state = port & ((1 << 0) | (1 << 2) | (1 << 8) | (1 << 12));
        if reported_port != Some(state) {
            reported_port = Some(state);
            log::info!(
                "USB host port: attached={}, enabled={}, reset={}, power={}, status={:08x}",
                state & 1 != 0,
                state & (1 << 2) != 0,
                state & (1 << 8) != 0,
                state & (1 << 12) != 0,
                port,
            );
        }
        let connected = usbhost::midi_connected();
        if reported != Some(connected) && !sender.is_full()
            && sender
                .try_send(AppEvent::Ui(UiEvent::UsbConnection { connected }))
                .is_ok()
            {
                reported = Some(connected);
                if connected {
                    let (vendor, product) = usbhost::get_device_info();
                    log::info!(
                        "USB MIDI device CONNECTED - VID:{:04X} PID:{:04X}",
                        vendor,
                        product
                    );
                }
            }
        Systick::delay(10.millis()).await;
    }
}
