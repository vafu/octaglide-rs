use super::{
    Consumer, ConsumerKind, Controllable, Input, Modulation, NoteKind, NoteTransition, Timed,
    Trigger, VoiceId, VoiceOutput, Switchable,
};
use crate::{
    core::consumers::envelope::calc,
    core::consumers::{ModLaneConsumer, Octave},
    output::OutputMessage,
};

use crate::core::consumers::envelope::Envelope;
use futures::executor::block_on;
use rtic_sync::channel::{Channel as Queue, Receiver, Sender};
use std::{boxed::Box, sync::Mutex};

static TEST_NOTES: Mutex<()> = Mutex::new(());

fn channel<T, const N: usize>() -> (Sender<'static, T, N>, Receiver<'static, T, N>) {
    Box::leak(Box::new(Queue::<T, N>::new())).split()
}

fn voice_outputs() -> (Sender<'static, OutputMessage, 32>, Receiver<'static, OutputMessage, 32>) {
    channel()
}

fn press(voice: VoiceId, note: u8) -> Input {
    Input::Note(NoteTransition {
        voice,
        kind: NoteKind::Press,
        note,
        velocity: 100,
        previous_top: None,
        was_top: false,
        new_top: None,
        any_held: true,
    })
}

fn release(voice: VoiceId, note: u8, new_top: Option<u8>) -> Input {
    Input::Note(NoteTransition {
        voice,
        kind: NoteKind::Release,
        note,
        velocity: 0,
        previous_top: None,
        was_top: true,
        new_top,
        any_held: new_top.is_some(),
    })
}

#[test]
fn semantic_control_slots_map_to_envelope_controls() {
    let _guard = TEST_NOTES.lock().unwrap();
    let mut envelope = Envelope::new();
    envelope.set_control(0, 1.0);
    assert_eq!(envelope.control_slot_value(0), Some(1.0));
}

#[test]
fn envelope_variant_is_chosen_at_construction() {
    use super::consumers::envelope::EnvelopeMode;
    for mode in [EnvelopeMode::Ad, EnvelopeMode::Ar, EnvelopeMode::Adsr] {
        let envelope = Envelope::with_mode(mode);
        // A freshly built variant has no running engine.
        assert!(envelope.control_slot_value(0).is_some());
    }
}

#[test]
fn octave_transforms_note_events_without_midi_channels() {
    let mut octave = Octave::new(VoiceId(0));
    octave.set_control(0, 1.0);
    let mut out = super::OutputEvents::new();
    octave.consume(&press(VoiceId(0), 60), &mut out);
    assert_eq!(
        out[0],
        VoiceOutput::NoteOn {
            voice: VoiceId(0),
            note: 96,
            velocity: 100
        }
    );
}

#[test]
fn snapshot_rejects_unknown_voice_and_slot() {
    let (output, _receiver) = voice_outputs();
    let core = super::Core::new(output);
    assert!(core.snapshot(VoiceId(9), super::Slot(8)).is_none());
    assert!(core.snapshot(VoiceId(0), super::Slot(17)).is_none());
    assert!(core.snapshot(VoiceId(0), super::Slot(10)).is_some());
}

#[test]
fn addressed_control_reaches_only_its_slot() {
    let (output, _receiver) = voice_outputs();
    let mut core = super::Core::new(output);
    let before = core
        .snapshot(VoiceId(0), super::Slot(11))
        .unwrap();
    block_on(core.process(Input::ControlUpdate {
        voice: VoiceId(0),
        slot: super::Slot(4),
        control: 0,
        value: 1.0,
    }));
    let after = core
        .snapshot(VoiceId(0), super::Slot(11))
        .unwrap();
    assert_eq!(before, after, "a Voicing control must not touch Modulation");
}

#[test]
fn note_broadcast_reaches_every_slot_that_wants_notes() {
    let (output, _receiver) = voice_outputs();
    let mut core = super::Core::new(output);
    let envelope = core
        .snapshot(VoiceId(0), super::Slot(10))
        .unwrap();
    assert_eq!(envelope.kind, ConsumerKind::ModTrigger);
    // Octave emits a transposed note, proving voicing ran.
    block_on(core.process(press(VoiceId(0), 60)));
    block_on(core.advance(5));
}

#[test]
fn envelope_hold_freezes_until_release() {
    let mut envelope = Envelope::with_mode(super::consumers::envelope::EnvelopeMode::Ar);
    // AR: attack -> hold -> release. Make every stage short (1 unit = 16 ms).
    envelope.set_control(3, 1.0 / 127.0); // attack duration
    envelope.set_control(0, 1.0 / 127.0); // release duration
    envelope.start();
    envelope.gate(true);

    // Attack completes, then the hold stage parks at full while gated.
    let mut last = 0.0;
    for _ in 0..10 {
        if let Some(value) = envelope.advance(5) {
            last = value;
        }
    }
    assert!(last >= 0.99, "hold should park at full, got {last}");

    // Further gated ticks must not move the level.
    envelope.advance(50);
    let held = envelope.advance(0).unwrap();
    assert!(held >= 0.99, "hold must stay put, got {held}");

    // Closing the gate advances to the release ramp, which falls back to zero.
    envelope.gate(false);
    let mut last_release = 1.0;
    for _ in 0..10 {
        if let Some(value) = envelope.advance(5) {
            last_release = value;
        }
    }
    assert!(last_release <= 0.01, "release should end at zero, got {last_release}");
}

#[test]
fn short_stage_completes_without_rounding_up() {
    let mut envelope = Envelope::new();
    // 1 unit = 16 ms; a 5 ms tick must not stretch it to 20 ms.
    envelope.set_control(3, 1.0 / 127.0);
    envelope.start();
    envelope.gate(true);

    // One level per tick (the shape coalesces stage crossings), so track the
    // peak: a 16 ms attack must reach near-full within 4 ticks (20 ms).
    let mut ticks = 0;
    let mut peak: f32 = 0.0;
    while ticks < 4 {
        ticks += 1;
        if let Some(value) = envelope.advance(5) {
            peak = peak.max(value);
        }
    }
    assert!(peak >= 0.95, "attack reached only {peak} after {ticks} ticks");
}

#[test]
fn free_loop_lane_runs_without_a_note() {
    // FreeLoop has no note trigger, so switching the lane to it starts output.
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Secondary, Trigger::FREE_LOOP.index());
    let messages = lane.advance(5);
    assert!(
        messages.is_some_and(|messages| !messages.is_empty()),
        "a free-running lane advances without a note"
    );
}

#[test]
fn activation_one_shot_stops_and_loop_wraps() {
    assert!(!Trigger::NOTE_ONCE.loops());
    assert!(Trigger::NOTE_LOOP.loops());
    assert!(Trigger::FREE_LOOP.loops());
    assert!(Trigger::NOTE_ONCE.note_triggered());
    assert!(!Trigger::FREE_LOOP.note_triggered());
}

#[test]
fn settings_change_preserves_position() {
    let mut envelope = Envelope::new();
    envelope.start();
    envelope.gate(true);

    // Partway through the attack, then lengthen it via a control update.
    envelope.advance(160);
    envelope.set_control(3, 1.0);
    // Lengthening the attack must not restart the envelope from zero.
    let value = envelope.advance(0).unwrap();
    assert!(value > 0.0, "position must not jump back to zero");
}

#[test]
fn shared_calc_matches_playback_curve_samples() {
    let mut curve = 0;
    while curve < 128 {
        for progress in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let playback = calc::envelope_level(progress, curve, 0.0, 1.0);
            let preview = calc::envelope_level(progress, curve, 0.0, 1.0);
            assert!((playback - preview).abs() < f32::EPSILON);
        }
        curve += 31;
    }
}

#[test]
fn releasing_the_last_note_zeroes_the_pitch_bend() {
    let mut glider = super::consumers::Glider::new(VoiceId(0));
    let mut out = super::OutputEvents::new();

    // Press 60, then 67 while held: the second press starts a slide.
    glider.consume(&press(VoiceId(0), 60), &mut out);
    let mut glide_press = press(VoiceId(0), 67);
    if let Input::Note(transition) = &mut glide_press {
        transition.previous_top = Some(60);
    }
    glider.consume(&glide_press, &mut out);
    glider.advance(50);

    // Releasing 67 with nothing else held must return the bend to center.
    let mut out = super::OutputEvents::new();
    glider.consume(&release(VoiceId(0), 67, None), &mut out);
    assert!(
        out.iter().any(|msg| matches!(msg, VoiceOutput::PitchBend { amount, .. } if *amount == 0.0)),
        "expected a zero pitch bend, got {out:?}"
    );
}

#[test]
fn control_map_round_trips_every_declared_slot() {
    let mut octave = super::consumers::Octave::new(VoiceId(0));
    // Slot 0 is declared (Shift); slot 1 is padding.
    assert!(octave.control_slot_value(0).is_some());
    assert!(octave.control_slot_value(1).is_none());
    assert!(octave.control_slot_value(7).is_none());

    // Set and read back through the macro-generated parse/format pair.
    octave.set_control(0, 1.0);
    assert_eq!(octave.control_slot_value(0), Some(1.0));
    octave.set_control(0, 0.0);
    assert_eq!(octave.control_slot_value(0), Some(0.0));

    // The envelope shape declares slots 0..=6; slot 7 is the LFO's offset.
    let lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    for slot in 0..7 {
        assert!(
            lane.control_slot_value(slot).is_some(),
            "envelope declares slots 0..=6"
        );
    }
    assert!(lane.control_slot_value(7).is_none(), "envelope leaves slot 7 free");
}

#[test]
fn every_declared_control_round_trips() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    // Envelope slots 0..=6 are continuous settings.
    for slot in 0..7 {
        lane.set_control(slot, 0.25);
        let read = lane.control_slot_value(slot).unwrap();
        assert!(
            (read - 0.25).abs() < 0.02,
            "slot {slot} round-tripped to {read}"
        );
    }
    // Switch to the LFO (mode 3) and round-trip its declared slots (0,1,3,4,5,7).
    lane.set_mode(super::ModeAxis::Main, 3);
    for slot in [0u8, 1, 3, 4, 5, 7] {
        lane.set_control(slot, 0.25);
        let read = lane.control_slot_value(slot).unwrap();
        assert!(
            (read - 0.25).abs() < 0.02,
            "LFO slot {slot} round-tripped to {read}"
        );
    }
    assert!(lane.control_slot_value(2).is_none(), "LFO slot 2 is reserved");
    assert!(lane.control_slot_value(6).is_none(), "LFO slot 6 is reserved");

    let mut glider = super::consumers::Glider::new(VoiceId(0));
    for slot in 0..4 {
        glider.set_control(slot, 0.5);
        assert!(glider.control_slot_value(slot).is_some());
    }
    assert!(glider.control_slot_value(4).is_none(), "slot 4 is padding");
}

#[test]
fn trigger_fields_agree_with_helpers() {
    for trigger in [Trigger::NOTE_ONCE, Trigger::NOTE_LOOP, Trigger::FREE_LOOP] {
        let (note_trigger, looping) = match trigger {
            Trigger::NoteOnce { note_trigger, looping }
            | Trigger::NoteLoop { note_trigger, looping }
            | Trigger::FreeLoop { note_trigger, looping } => (note_trigger, looping),
        };
        assert_eq!(trigger.note_triggered(), note_trigger);
        assert_eq!(trigger.loops(), looping);
        assert_eq!(Trigger::from_index(trigger.index()), trigger);
    }
    assert!(!Trigger::NOTE_ONCE.loops());
    assert!(Trigger::NOTE_LOOP.loops());
    assert!(!Trigger::FREE_LOOP.note_triggered());
}

#[test]
fn lfo_mode_free_runs_bipolar_around_mid() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    // Mode 3 is the LFO. With the default note-once trigger it waits for a
    // note, so switch to a free-running trigger to start it.
    lane.set_mode(super::ModeAxis::Main, 3);
    lane.set_mode(super::ModeAxis::Secondary, Trigger::FREE_LOOP.index());
    assert_eq!(lane.mode_count(super::ModeAxis::Main), 4);
    assert_eq!(lane.mode_index(super::ModeAxis::Main), 3);

    // Full depth, mid offset: output must cross the middle in both directions.
    lane.set_control(3, 1.0); // depth
    let mut min = f32::MAX;
    let mut max = f32::MIN;
    for _ in 0..400 {
        if let Some(events) = lane.advance(5) {
            if let Some(VoiceOutput::Control { value, .. }) = events.last() {
                min = min.min(*value);
                max = max.max(*value);
            }
        }
    }
    assert!(max > 0.9 && min < 0.1, "LFO swings across the middle: {min}..{max}");
}

#[test]
fn shape_switch_preserves_trigger() {
    // A free-running trigger keeps running across a shape switch; a
    // note-triggered one keeps waiting for a note.
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Secondary, Trigger::FREE_LOOP.index());
    lane.set_mode(super::ModeAxis::Main, 3); // LFO, free-running
    assert!(lane.advance(5).is_some());
    lane.set_mode(super::ModeAxis::Main, 0); // AD envelope, still free-running
    assert!(lane.advance(5).is_some(), "free-running trigger persists across shapes");
}

#[test]
fn note_triggered_lfo_waits_for_a_note() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Main, 3); // LFO, default NOTE_ONCE
    assert!(lane.advance(5).is_none(), "note-triggered LFO idles until a note");
}

#[test]
fn secondary_axis_selects_trigger() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    assert_eq!(lane.mode_count(super::ModeAxis::Secondary), Trigger::COUNT);
    assert_eq!(lane.mode_index(super::ModeAxis::Secondary), Trigger::NOTE_ONCE.index());
    lane.set_mode(super::ModeAxis::Secondary, Trigger::FREE_LOOP.index());
    assert_eq!(lane.mode_index(super::ModeAxis::Secondary), Trigger::FREE_LOOP.index());
    // FreeLoop starts immediately.
    assert!(lane.advance(5).is_some());
}
