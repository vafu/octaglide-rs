//! Core event loop and per-event dispatch.

use futures::future::Either;

use crate::{
    app_event::{AppEvent, AppReceiver},
    core::{Clock, ClockShared, Core, Routed},
    midi::MidiController,
    output::{OutputMessage, OutputSender},
    ui::{Controller, UiWriter},
};

/// Milliseconds between animation ticks.
pub const TICK_MS: u32 = crate::core::DEFAULT_TICK_MS;

/// Redraw the animated display at 15 fps (13 x 5 ms).
const ANIMATION_DIVISOR: u8 = 13;

/// Core's event loop: dispatch one input, then publish UI status.
///
/// Publishing lives here, not in Core. Core answers `status(voice, slot)` for
/// whatever address it is given; this loop resolves the UI's own selection
/// into that query. Every event and every tick is followed by a publish, so a
/// MIDI edit or an animation step can never leave the display stale.
pub struct CoreLoop<'a> {
    core: &'a mut Core,
    ui: &'a mut Controller,
    midi: &'a MidiController,
    output: &'a mut OutputSender,
    animation_ticks: u8,
}

impl<'a> CoreLoop<'a> {
    pub fn new(
        core: &'a mut Core,
        ui: &'a mut Controller,
        midi: &'a MidiController,
        output: &'a mut OutputSender,
    ) -> Self {
        Self {
            core,
            ui,
            midi,
            output,
            animation_ticks: 0,
        }
    }

    /// Publishes the current status for the UI's selection.
    ///
    /// The lane bar draws the whole section, so gather all four slots too.
    pub fn publish(&mut self) {
        let selected = self.ui.selected();
        let status = self.core.status(selected.voice, selected.slot());
        let mut lanes = [None; 4];
        for (lane, snapshot) in lanes.iter_mut().enumerate() {
            *snapshot = self.core.snapshot(
                selected.voice,
                crate::core::Slot::of(selected.section, lane as u8),
            );
        }
        self.ui.publish(status, lanes);
    }

    /// Handles one application event, then republishes status.
    pub async fn event(&mut self, event: AppEvent, at_ms: u32) {
        match event {
            AppEvent::Midi(msg) => {
                if matches!(msg, midi_msg::MidiMsg::SystemRealTime { .. }) {
                    self.output.send(OutputMessage::Raw(msg.clone())).await.ok();
                }
                if let Some(inputs) = self.midi.translate(&msg, at_ms) {
                    for input in inputs {
                        let routed = self.core.process(input).await;
                        // Only an unclaimed CC passes through raw; notes and
                        // addressed edits ignore the routed flag.
                        if routed == Routed::Unhandled
                            && matches!(input, crate::core::Input::Control { .. })
                        {
                            if self.output.is_full() {
                                crate::output::note_full();
                            }
                            if self
                                .output
                                .send(OutputMessage::Raw(msg.clone()))
                                .await
                                .is_err()
                            {
                                log::warn!("output channel closed (raw routed)");
                            }
                        }
                    }
                } else {
                    // Unhandled message (clock, sysex, LSB CC, ...): forward raw.
                    if self.output.is_full() {
                        crate::output::note_full();
                    }
                    if self.output.send(OutputMessage::Raw(msg)).await.is_err() {
                        log::warn!("output channel closed (raw)");
                    }
                }
            }
            AppEvent::Ui(event) => {
                let selected = self.ui.selected();
                let snapshot = self.core.snapshot(selected.voice, selected.slot());
                let updates = self.ui.handle(event, snapshot);
                for input in updates {
                    self.core.process(input).await;
                }
            }
        }
        self.publish();
    }

    /// Advances timed consumers by one tick.
    ///
    /// Status is published only on the animation slot: it is the expensive
    /// part (selected activity plus every lane level), and the panel cannot
    /// consume more than ~25 fps anyway.
    pub async fn tick(&mut self, delta_ms: u32) {
        self.core.advance(delta_ms).await;
        self.animation_ticks = self.animation_ticks.wrapping_add(1);
        if self.animation_ticks >= ANIMATION_DIVISOR {
            self.animation_ticks = 0;
            self.publish();
        }
    }
}

/// Handles one event and republishes, for callers that own their own Core.
#[cfg(any(feature = "host", test))]
pub async fn handle_event(
    core: &mut Core,
    ui: &mut Controller,
    midi: &MidiController,
    output: &mut OutputSender,
    event: AppEvent,
    at_ms: u32,
) {
    CoreLoop::new(core, ui, midi, output)
        .event(event, at_ms)
        .await;
}

/// Runs Core's event loop for the lifetime of the runtime.
pub async fn run_core<C: Clock>(
    core: &mut Core,
    mut receiver: AppReceiver,
    mut output: OutputSender,
    ui_writer: UiWriter,
    clock: &'static ClockShared,
) -> ! {
    let mut ui = Controller::new(ui_writer);
    let midi = MidiController::with_clock(clock);
    let mut loop_state = CoreLoop::new(core, &mut ui, &midi, &mut output);
    loop_state.publish();
    let mut tick_ms = crate::core::tick_ms();
    let mut last_tick = C::now_ms();
    let mut stats_at = last_tick;
    let mut max_delta = 0u32;
    let mut stalls = 0u32;
    let mut reported_full = 0u32;

    // Absolute tick deadline. Recreating `delay_ms(TICK_MS)` after every
    // event used to postpone the tick indefinitely under event traffic, and
    // the resulting gap looked like a stall.
    let mut next_tick = last_tick.wrapping_add(tick_ms);

    loop {
        let now = C::now_ms();
        tick_ms = crate::core::tick_ms();
        if now.wrapping_sub(next_tick) as i32 >= 0 {
            let delta = now.wrapping_sub(last_tick);
            last_tick = now;
            max_delta = max_delta.max(delta);
            if delta > tick_ms + 10 {
                stalls += 1;
            }
            loop_state.tick(delta).await;
            next_tick = C::now_ms().wrapping_add(tick_ms);

            let now = C::now_ms();
            if now.wrapping_sub(stats_at) >= 2000 {
                stats_at = now;
                let full = crate::output::full_count();
                log::info!(
                    "core 2s ({} ms): max tick {} ms, stalls {}, output full {}",
                    tick_ms,
                    max_delta,
                    stalls,
                    full.wrapping_sub(reported_full)
                );
                reported_full = full;
                max_delta = 0;
                stalls = 0;
            }
            continue;
        }

        let remaining = next_tick.wrapping_sub(now);
        let receive = receiver.recv();
        let delay = C::delay_ms(remaining);
        futures::pin_mut!(receive, delay);
        if let Either::Left((Ok(event), _)) = futures::future::select(receive, delay).await {
            let now = C::now_ms();
            loop_state.event(event, now).await;
        }
    }
}
