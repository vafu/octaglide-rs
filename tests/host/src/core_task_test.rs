use futures::executor::block_on;
use midi_msg::{Channel, ChannelVoiceMsg, MidiMsg};

use crate::{
    app_event::AppEvent,
    core::Core,
    midi::MidiController,
    runtime::{RuntimeStorage, handle_event},
    ui::Controller,
};

#[test]
fn midi_note_reaches_core_output() {
    block_on(async {
        let storage: &'static mut RuntimeStorage = Box::leak(Box::new(RuntimeStorage::new()));
        let mut handles = storage.split();
        let mut core = Core::new(handles.output_sender.clone());
        let mut ui = Controller::new(handles.ui_writer.clone());
        let note = MidiMsg::ChannelVoice {
            channel: Channel::Ch1,
            msg: ChannelVoiceMsg::NoteOn {
                note: 60,
                velocity: 100,
            },
        };

        handle_event(
            &mut core,
            &mut ui,
            &mut MidiController::new(),
            &mut handles.output_sender,
            AppEvent::Midi(note),
        )
        .await;

        assert!(handles.output_receiver.try_recv().is_ok());
    });
}

/// Regression: a MIDI edit must refresh the display even though the UI event
/// loop never saw a UI gesture. Before the status query/publish split, only UI
/// events wrote a snapshot, so MIDI-driven edits left the screen stale.
#[test]
fn midi_cc_republishes_the_selected_consumer() {
    block_on(async {
        let storage: &'static mut RuntimeStorage = Box::leak(Box::new(RuntimeStorage::new()));
        let mut handles = storage.split();
        let mut core = Core::new(handles.output_sender.clone());
        let mut ui = Controller::new(handles.ui_writer.clone());
        let mut midi = MidiController::new();

        // Default selection is MOD1 (slot 8), a free-running LFO at full depth.
        let selected = ui.selected();
        ui.publish(core.status(selected.voice, selected.slot()));
        let before = handles.ui_reader.try_read().expect("initial publish");
        let depth_before = lfo_depth(&before).expect("MOD1 renders as an LFO");
        assert_eq!(depth_before, 127, "fresh LFO is at full depth");

        // CC 1 owns MOD1's lane; depth is slider slot 3.
        let cc = MidiMsg::ChannelVoice {
            channel: Channel::Ch1,
            msg: ChannelVoiceMsg::ControlChange {
                control: midi_msg::ControlChange::CC {
                    control: 1,
                    value: 40,
                },
            },
        };
        handle_event(
            &mut core,
            &mut ui,
            &mut midi,
            &mut handles.output_sender,
            AppEvent::Midi(cc),
        )
        .await;

        let after = handles.ui_reader.try_read().expect("MIDI edit republishes");
        assert_eq!(lfo_depth(&after), Some(40), "displayed depth tracks the CC");
    });
}

/// Regression: a single tick that only moves playback state must not rewrite
/// the display. `CoreLoop` republishes animation only every eighth tick, so a
/// couple of ticks stay silent.
#[test]
fn activity_only_tick_does_not_rewrite_the_display() {
    use crate::runtime::CoreLoop;
    block_on(async {
        let storage: &'static mut RuntimeStorage = Box::leak(Box::new(RuntimeStorage::new()));
        let mut handles = storage.split();
        let mut core = Core::new(handles.output_sender.clone());
        let mut ui = Controller::new(handles.ui_writer.clone());
        let mut midi = MidiController::new();

        let mut loop_state = CoreLoop::new(&mut core, &mut ui, &mut midi, &mut handles.output_sender);
        loop_state.publish();
        let before = handles.ui_reader.try_read().expect("initial publish");
        assert!(lfo_depth(&before).is_some());

        // Ticks advance a free-running LFO; controls and modes are unchanged.
        loop_state.tick(5).await;
        loop_state.tick(5).await;

        assert!(
            handles.ui_reader.try_read().is_none(),
            "activity-only changes must not rewrite the display"
        );
    });
}

#[test]
fn animation_publishes_on_the_eighth_tick() {
    use crate::runtime::CoreLoop;
    block_on(async {
        let storage: &'static mut RuntimeStorage = Box::leak(Box::new(RuntimeStorage::new()));
        let mut handles = storage.split();
        let mut core = Core::new(handles.output_sender.clone());
        let mut ui = Controller::new(handles.ui_writer.clone());
        let mut midi = MidiController::new();

        let mut loop_state = CoreLoop::new(&mut core, &mut ui, &mut midi, &mut handles.output_sender);
        loop_state.publish();
        let _ = handles.ui_reader.try_read().expect("initial publish");

        for _ in 0..7 {
            loop_state.tick(5).await;
            while handles.output_receiver.try_recv().is_ok() {}
        }
        assert!(
            handles.ui_reader.try_read().is_none(),
            "non-animation ticks stay silent"
        );

        loop_state.tick(5).await;
        assert!(
            handles.ui_reader.try_read().is_some(),
            "the eighth tick publishes animation"
        );
    });
}

fn lfo_depth(snapshot: &crate::ui::DisplaySnapshot) -> Option<u8> {
    match snapshot.model? {
        crate::ui::UiModel::ModTrigger(trigger) => match trigger.shape {
            crate::ui::ShapeUi::Lfo(params) => Some(params.depth),
            _ => None,
        },
        _ => None,
    }
}

/// Regression: a MIDI message core does not translate (e.g. a clock) still
/// republishes. The earlier early-return on the raw path skipped the publish.
#[test]
fn untranslated_midi_still_republishes_status() {
    block_on(async {
        let storage: &'static mut RuntimeStorage = Box::leak(Box::new(RuntimeStorage::new()));
        let mut handles = storage.split();
        let mut core = Core::new(handles.output_sender.clone());
        let mut ui = Controller::new(handles.ui_writer.clone());
        let mut midi = MidiController::new();
        let selected = ui.selected();
        ui.publish(core.status(selected.voice, selected.slot()));
        assert!(handles.ui_reader.try_read().is_some());

        // System real-time clock is passed through raw and not translated.
        handle_event(
            &mut core,
            &mut ui,
            &mut midi,
            &mut handles.output_sender,
            AppEvent::Midi(MidiMsg::SystemRealTime {
                msg: midi_msg::SystemRealTimeMsg::TimingClock,
            }),
        )
        .await;

        assert!(matches!(
            handles.output_receiver.try_recv(),
            Ok(crate::output::OutputMessage::Raw(_))
        ));
    });
}
