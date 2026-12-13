//! Teensy-specific MIDI transports.

use enum_dispatch::enum_dispatch;
use heapless::Deque;
use midi_msg::{MidiMsg, ReceiverContext};
use teensy4_bsp::{hal::lpuart::Status, ral};

use crate::{
    app::MidiUart,
    core::ClockShared,
    app_event::AppSender,
    output::{OutputMessage, OutputSender},
    midi::{MidiBus, log_midi},
    teensy::usb::UsbMidiBus,
};

// TODO(octaglide-task-30): evaluate Elektron Turbo MIDI baud and buffer sizing.
const MIDI_BUF_SIZE: usize = 128;

/// Polymorphic bus type using enum dispatch for zero-cost abstraction
#[enum_dispatch(MidiBus)]
pub enum Bus {
    Uart(UartMidiBus),
    Usb(UsbMidiBus),
}

pub struct UartMidiBus {
    uart: MidiUart,

    tx_ctx: Option<u8>,
    tx_buf: Deque<u8, MIDI_BUF_SIZE>,

    rx_ctx: ReceiverContext,
    rx_buf: Deque<u8, MIDI_BUF_SIZE>,

    app_sender: AppSender,
    clock: &'static ClockShared,
    output: OutputSender,
}

impl UartMidiBus {
    pub fn new(
        uart: MidiUart,
        app_sender: AppSender,
        clock: &'static ClockShared,
        output: OutputSender,
    ) -> Self {
        Self {
            uart,
            app_sender,
            clock,
            output,
            tx_ctx: None,
            tx_buf: Deque::new(),
            rx_ctx: ReceiverContext::new(),
            rx_buf: Deque::new(),
        }
    }

    pub fn handle_interrupt(&mut self) {
        let status = self.uart.status();
        if status.contains(Status::RECEIVE_FULL) {
            while let Ok(Some(byte)) = self.uart.try_read() {
                if self.rx_buf.push_back(byte).is_err() {
                    log::warn!("MIDI RX buffer full; byte dropped");
                }
            }

            loop {
                if self.rx_buf.is_empty() {
                    break;
                }
                self.rx_buf.make_contiguous();
                let slice = self.rx_buf.as_slices().0;

                match MidiMsg::from_midi_with_context(slice, &mut self.rx_ctx) {
                    Ok((msg, len)) => {
                        // Clock ticks are folded into the shared clock here, so
                        // 24-PPQN traffic never enters (and overflows) the app
                        // queue. Only transport changes reach the core.
                        if let MidiMsg::SystemRealTime { msg } = &msg {
                            match msg {
                                midi_msg::SystemRealTimeMsg::TimingClock => self.clock.tick(),
                                midi_msg::SystemRealTimeMsg::Start => self.clock.start(),
                                midi_msg::SystemRealTimeMsg::Continue => self.clock.continue_(),
                                midi_msg::SystemRealTimeMsg::Stop => self.clock.stop(),
                                _ => {}
                            }
                            // Echo clock/transport immediately so downstream
                            // gear stays in sync with the source.
                            self.output
                                .try_send(OutputMessage::Raw(MidiMsg::SystemRealTime {
                                    msg: *msg,
                                }))
                                .ok();
                            self.drain_rx_queue(len);
                            continue;
                        }
                        if let Err(e) = self.app_sender.try_send(crate::app_event::AppEvent::Midi(msg)) {
                            log::error!("[MidiBus:CoreIn] {:?}", e);
                        }
                        self.drain_rx_queue(len);
                    }

                    Err(midi_msg::ParseError::UnexpectedEnd) => {
                        break;
                    }

                    Err(e) => {
                        log::error!("[MidiBus:Error reading] {:?}", e);
                        self.drain_rx_queue(1);
                    }
                }
            }
        }

        if status.contains(Status::TRANSMIT_EMPTY) {
            if let Some(byte) = self.tx_buf.pop_front() {
                self.uart.write_byte(byte);
            } else {
                unsafe {
                    ral::modify_reg!(ral::lpuart, &*ral::lpuart::LPUART8, CTRL, TIE: 0);
                }
            }
        }
    }

    pub fn send(&mut self, msg: &MidiMsg) {
        log_midi(">>>", None, msg);

        let bytes = msg.to_midi();
        let is_channel_msg = msg.is_channel_mode();
        let ctx = bytes[0];

        self.write_bytes(if is_channel_msg && self.tx_ctx == Some(ctx) {
            &bytes[1..]
        } else {
            &bytes
        });

        if is_channel_msg {
            self.tx_ctx = Some(ctx);
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if let Err(e) = self.tx_buf.push_back(byte) {
                log::error!("error pushing bytes {:?}", e)
            }
        }
        if !self.tx_buf.is_empty() {
            unsafe {
                ral::modify_reg!(ral::lpuart, &*ral::lpuart::LPUART8, CTRL, TIE: 1);
            }
        }
    }

    fn drain_rx_queue(&mut self, len: usize) {
        for _ in 0..len {
            unsafe {
                self.rx_buf.pop_front_unchecked();
            }
        }
    }
}

/// Implement MidiBus trait for UART bus
impl MidiBus for UartMidiBus {
    fn poll(&mut self) {
        self.handle_interrupt();
    }

    fn send(&mut self, msg: &MidiMsg) {
        self.send(msg);
    }
}
