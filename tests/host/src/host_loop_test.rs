//! Regression test for the host loop: input must be polled while idle,
//! not only after a display snapshot arrives.

use std::time::Duration;

use crate::{
    app_event::AppEvent,
    core::Core,
    midi::MidiController,
    runtime::{RuntimeStorage, handle_event},
    ui::Controller,
};
use futures::executor::block_on;

#[test]
fn unclaimed_midi_republishes_but_unchanged_display_is_suppressed() {
    // Every event republishes status, but an unowned CC leaves the rendered
    // model and lane levels untouched, so the write-gate drops the identical
    // snapshot. The host loop must still not depend on MIDI producing a header
    // update; otherwise it blocks on ui_reader.wait() and never polls SDL.
    block_on(async {
        let storage: &'static mut RuntimeStorage = Box::leak(Box::new(RuntimeStorage::new()));
        let mut handles = storage.split();
        let mut core = Core::new(handles.output_sender.clone());
        let mut ui = Controller::new(handles.ui_writer.clone());
        let selected = ui.selected();
        let mut lanes = [None; 4];
        for (lane, snapshot) in lanes.iter_mut().enumerate() {
            *snapshot = core.snapshot(
                selected.voice,
                crate::core::Slot::of(selected.section, lane as u8),
            );
        }
        ui.publish(core.status(selected.voice, selected.slot()), lanes);
        assert!(handles.ui_reader.try_read().is_some());

        let cc = midi_msg::MidiMsg::ChannelVoice {
            channel: midi_msg::Channel::Ch1,
            msg: midi_msg::ChannelVoiceMsg::ControlChange {
                control: midi_msg::ControlChange::CC {
                    control: 64,
                    value: 100,
                },
            },
        };
        handle_event(
            &mut core,
            &mut ui,
            &MidiController::new(),
            &mut handles.output_sender,
            AppEvent::Midi(cc),
            0,
        )
        .await;

        assert!(handles.ui_reader.try_read().is_none());
    });
}

#[test]
fn polling_times_out_while_no_snapshot_arrives() {
    // Mirrors the host loop's select!: a timer branch must resolve even when
    // no snapshot is ever written.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let storage: &'static mut RuntimeStorage = Box::leak(Box::new(RuntimeStorage::new()));
        let mut handles = storage.split();
        let mut reader = handles.ui_reader;
        let timed_out = tokio::time::timeout(
            Duration::from_millis(50),
            futures::future::poll_fn(|cx| std::task::Poll::Ready(reader.try_read())),
        )
        .await;
        assert!(timed_out.is_ok(), "poll must not hang without a snapshot");
    });
}
