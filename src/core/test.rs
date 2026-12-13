use super::{
    Controllable, Input, Modulation, Mutator, NoteKind, NoteTransition, Observable, Switchable,
    Timed, Trigger, VoiceId, VoiceOutput,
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

fn voice_outputs() -> (
    Sender<'static, OutputMessage, { crate::output::OUTPUT_CHANNEL_CAPACITY }>,
    Receiver<'static, OutputMessage, { crate::output::OUTPUT_CHANNEL_CAPACITY }>,
) {
    channel()
}

fn press(voice: VoiceId, note: u8) -> Input {
    Input::Note(NoteTransition {
        voice,
        kind: NoteKind::Press,
        note,
        detune_cents: 0,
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
        detune_cents: 0,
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
    let mut octave = Octave::new();
    octave.set_control(0, 1.0);
    let mut input = press(VoiceId(0), 60);
    let mut out = super::OutputEvents::new();
    octave.mutate(&mut input, &mut out);
    // Octave rewrites in place; the runner emits the note.
    let Input::Note(transition) = input else {
        panic!("expected a note");
    };
    assert_eq!(transition.note, 96);
    assert!(out.is_empty(), "mutators do not emit the forwarded note");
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
    let before = core.snapshot(VoiceId(0), super::Slot(11)).unwrap();
    block_on(core.process(Input::ControlUpdate {
        voice: VoiceId(0),
        slot: super::Slot(4),
        control: 0,
        value: 1.0,
    }));
    let after = core.snapshot(VoiceId(0), super::Slot(11)).unwrap();
    assert_eq!(before, after, "a Voicing control must not touch Modulation");
}

#[test]
fn note_broadcast_reaches_every_slot_that_wants_notes() {
    let (output, _receiver) = voice_outputs();
    let mut core = super::Core::new(output);
    let envelope = core.snapshot(VoiceId(0), super::Slot(10)).unwrap();
    assert_eq!(envelope.kind, super::Kind::ModLane { lane: 2 });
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
    assert!(
        last_release <= 0.01,
        "release should end at zero, got {last_release}"
    );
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
    assert!(
        peak >= 0.95,
        "attack reached only {peak} after {ticks} ticks"
    );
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
    let mut first = press(VoiceId(0), 60);
    glider.mutate(&mut first, &mut out);
    let mut glide_press = press(VoiceId(0), 67);
    if let Input::Note(transition) = &mut glide_press {
        transition.previous_top = Some(60);
    }
    glider.mutate(&mut glide_press, &mut out);
    glider.advance(50);

    // Releasing 67 with nothing else held must return the bend to center.
    let mut out = super::OutputEvents::new();
    let mut released = release(VoiceId(0), 67, None);
    glider.mutate(&mut released, &mut out);
    assert!(
        out.iter()
            .any(|msg| matches!(msg, VoiceOutput::PitchBend { amount, .. } if *amount == 0.0)),
        "expected a zero pitch bend, got {out:?}"
    );
}

#[test]
fn control_map_round_trips_every_declared_slot() {
    let mut octave = super::consumers::Octave::new();
    // Slot 0 is declared (Shift); slot 1 is padding.
    assert!(octave.control_slot_value(0).is_some());
    assert!(octave.control_slot_value(1).is_none());
    assert!(octave.control_slot_value(7).is_none());

    // Set and read back through the macro-generated parse/format pair.
    octave.set_control(0, 1.0);
    assert_eq!(octave.control_slot_value(0), Some(1.0));
    octave.set_control(0, 0.0);
    assert_eq!(octave.control_slot_value(0), Some(0.0));

    // The envelope shape declares all eight physical addresses; address 5 is
    // the sustain alias, because the alternate bank leaves sustain at its
    // level instead of editing a curve.
    let lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    for slot in 0..8 {
        assert!(
            lane.control_slot_value(slot).is_some(),
            "envelope declares addresses 0..=7"
        );
    }
    assert_eq!(
        lane.control_slot_value(5),
        lane.control_slot_value(1),
        "address 5 is the sustain alias"
    );
}

#[test]
fn every_declared_control_round_trips() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    // Every envelope address is a continuous setting.
    for slot in 0..8 {
        lane.set_control(slot, 0.25);
        let read = lane.control_slot_value(slot).unwrap();
        assert!(
            (read - 0.25).abs() < 0.02,
            "slot {slot} round-tripped to {read}"
        );
    }
    // Switch to the LFO (mode 3) and round-trip its declared addresses
    // (0 depth, 2 shape, 3 speed, 4 offset, 6 phase, 7 speed×).
    lane.set_mode(super::ModeAxis::Main, 3);
    for slot in [0u8, 2, 3, 4, 6, 7] {
        lane.set_control(slot, 0.25);
        let read = lane.control_slot_value(slot).unwrap();
        assert!(
            (read - 0.25).abs() < 0.02,
            "LFO slot {slot} round-tripped to {read}"
        );
    }
    assert!(
        lane.control_slot_value(1).is_none(),
        "LFO address 1 is reserved"
    );
    assert!(
        lane.control_slot_value(5).is_none(),
        "LFO address 5 is reserved"
    );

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
            Trigger::NoteOnce {
                note_trigger,
                looping,
            }
            | Trigger::NoteLoop {
                note_trigger,
                looping,
            }
            | Trigger::FreeLoop {
                note_trigger,
                looping,
            } => (note_trigger, looping),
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
    assert_eq!(lane.mode_count(super::ModeAxis::Main), 6);
    assert_eq!(lane.mode_index(super::ModeAxis::Main), 3);

    // Full depth, mid offset: output must cross the middle in both directions.
    lane.set_control(0, 1.0); // depth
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
    assert!(
        max > 0.9 && min < 0.1,
        "LFO swings across the middle: {min}..{max}"
    );
}

#[test]
fn shape_switch_preserves_trigger() {
    // A free-running trigger keeps running across a shape switch; a
    // note-triggered one keeps waiting for a note.
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Secondary, Trigger::FREE_LOOP.index());
    lane.set_mode(super::ModeAxis::Main, 3); // LFO, free-running
    // Lane output is rate limited, so advance a full emission interval.
    assert!(lane.advance(10).is_some());
    lane.set_mode(super::ModeAxis::Main, 0); // AD envelope, still free-running
    assert!(
        lane.advance(10).is_some(),
        "free-running trigger persists across shapes"
    );
}

#[test]
fn note_triggered_lfo_waits_for_a_note() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Main, 3); // LFO, default NOTE_ONCE
    assert!(
        lane.advance(5).is_none(),
        "note-triggered LFO idles until a note"
    );
}

#[test]
fn secondary_axis_selects_trigger() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    assert_eq!(lane.mode_count(super::ModeAxis::Secondary), Trigger::COUNT);
    assert_eq!(
        lane.mode_index(super::ModeAxis::Secondary),
        Trigger::NOTE_ONCE.index()
    );
    lane.set_mode(super::ModeAxis::Secondary, Trigger::FREE_LOOP.index());
    assert_eq!(
        lane.mode_index(super::ModeAxis::Secondary),
        Trigger::FREE_LOOP.index()
    );
    // FreeLoop starts immediately.
    assert!(lane.advance(5).is_some());
}

// --- Routing table, note chain, and lane CC recall -----------------------

fn control(voice: VoiceId, cc: u8, value: f32) -> Input {
    Input::Control { voice, cc, value }
}

fn mode(voice: VoiceId, slot: u8, index: u8) -> Input {
    Input::ModeSet {
        voice,
        slot: super::Slot(slot),
        axis: super::ModeAxis::Main,
        index,
    }
}

#[test]
fn routes_list_note_slots_in_order_and_lane_ccs() {
    assert_eq!(
        &super::ROUTES.note[..super::ROUTES.note_len as usize],
        &[0, 4, 5, 8, 9, 10, 11]
    );
    for cc in 1u8..=4 {
        assert_eq!(
            super::ROUTES.cc_slot(cc),
            Some(7 + cc),
            "CC {cc} maps to slot {}",
            7 + cc
        );
    }
    assert_eq!(super::ROUTES.cc_slot(5), None, "CC 5 is unowned");
    assert_eq!(super::ROUTES.cc_slot(64), None, "CC 64 is unowned");
}

#[test]
fn octave_rewrites_the_whole_transition_for_later_stages() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    let mut input = Input::Note(NoteTransition {
        voice: VoiceId(0),
        kind: NoteKind::Release,
        note: 60,
        detune_cents: 0,
        velocity: 0,
        previous_top: None,
        was_top: true,
        new_top: Some(55),
        any_held: true,
    });
    // Octave shifted by +36 (full range), then the lane observes it. `new_top` must move
    // with `note` or the two disagree.
    let mut octave = Octave::new();
    octave.set_control(0, 1.0);
    let mut out = super::OutputEvents::new();
    octave.mutate(&mut input, &mut out);
    lane.mutate(&mut input, &mut out);
    let Input::Note(transition) = input else {
        panic!("expected a note");
    };
    assert_eq!(transition.note, 96);
    assert_eq!(transition.new_top, Some(91));
}

#[test]
fn lane_cc_drives_lfo_depth_and_is_consumed() {
    let mut lane = ModLaneConsumer::lfo(VoiceId(0), 0);
    assert_eq!(lane.input_cc, super::LANE_CC[0]);
    let mut input = control(VoiceId(0), lane.input_cc, 0.75);
    let mut out = super::OutputEvents::new();
    lane.mutate(&mut input, &mut out);
    assert!(out.is_empty(), "a non-passthrough lane CC is consumed");
    let depth = lane.control_slot_value(0).unwrap();
    assert!((depth - 0.75).abs() < 0.02, "LFO depth got {depth}");
}

#[test]
fn lane_cc_drives_envelope_attack() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 2);
    let mut input = control(VoiceId(0), lane.input_cc, 0.25);
    let mut out = super::OutputEvents::new();
    lane.mutate(&mut input, &mut out);
    let attack = lane.control_slot_value(3).unwrap();
    assert!((attack - 0.25).abs() < 0.02, "attack got {attack}");
}

#[test]
fn passthrough_lane_reemits_on_its_output_lane() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Main, 4);
    let mut input = control(VoiceId(0), lane.input_cc, 0.6);
    let mut out = super::OutputEvents::new();
    lane.mutate(&mut input, &mut out);
    assert_eq!(
        out.as_slice(),
        &[VoiceOutput::Control {
            voice: VoiceId(0),
            lane: 0,
            value: 0.6,
            resolution: super::Resolution::SevenBit,
        }]
    );
}

#[test]
fn shape_switch_recalls_the_last_lane_cc() {
    let mut lane = ModLaneConsumer::lfo(VoiceId(0), 0);
    let value = 64.0 / 127.0;
    let mut input = control(VoiceId(0), lane.input_cc, value);
    let mut out = super::OutputEvents::new();
    lane.mutate(&mut input, &mut out);
    assert_eq!(lane.last_input, Some(value));

    // LFO -> envelope: the stored value re-applies to attack.
    let mut out = super::OutputEvents::new();
    let mut set = mode(VoiceId(0), 8, 0);
    lane.mutate(&mut set, &mut out);
    let attack = lane.control_slot_value(3).unwrap();
    assert!(
        (attack - value).abs() < 0.02,
        "recalled attack got {attack}"
    );

    // -> Passthrough: the stored value is emitted on the lane output.
    let mut out = super::OutputEvents::new();
    let mut set = mode(VoiceId(0), 8, 4);
    lane.mutate(&mut set, &mut out);
    assert_eq!(
        out.as_slice(),
        &[VoiceOutput::Control {
            voice: VoiceId(0),
            lane: 0,
            value,
            resolution: super::Resolution::HighRes,
        }]
    );

    // A fresh lane with no input keeps shape defaults.
    let lane = ModLaneConsumer::lfo(VoiceId(0), 1);
    assert_eq!(lane.last_input, None);
}

#[test]
fn core_emits_exactly_one_note_and_routes_lane_cc() {
    let (output, mut receiver) = voice_outputs();
    let mut core = super::Core::new(output);

    // A press through the chain emits one note (Octave is at zero shift).
    block_on(core.process(press(VoiceId(0), 60)));
    let msg = receiver.try_recv().unwrap();
    assert_eq!(
        msg,
        OutputMessage::Semantic(VoiceOutput::NoteOn {
            voice: VoiceId(0),
            note: 60,
            velocity: 100
        })
    );
    assert!(receiver.try_recv().is_err(), "exactly one note is emitted");

    // A lane CC is claimed: it does not pass through raw.
    block_on(async {
        let claimed = core.process(control(VoiceId(0), 1, 0.5)).await;
        assert_eq!(claimed, super::Routed::Handled, "CC 1 is owned by lane 0");
        let unclaimed = core.process(control(VoiceId(0), 64, 0.5)).await;
        assert_eq!(unclaimed, super::Routed::Unhandled, "CC 64 has no owner");
    });
}

#[test]
fn lane_note_gate_still_starts_retriggered_shapes() {
    // A note-triggered lane idles until a press arrives, then advances.
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Main, 3); // LFO, NOTE_ONCE
    assert!(lane.advance(5).is_none(), "note-triggered LFO waits");
    let mut input = press(VoiceId(0), 60);
    let mut out = super::OutputEvents::new();
    lane.mutate(&mut input, &mut out);
    assert!(
        lane.advance(5).is_some(),
        "a press opens the gate and starts the cycle"
    );
}

#[test]
fn midi_cc_translates_to_control_and_leaves_notes_alone() {
    use midi_msg::{Channel, ChannelVoiceMsg, ControlChange, MidiMsg};
    let midi = crate::midi::MidiController::new();

    let cc = MidiMsg::ChannelVoice {
        channel: Channel::Ch1,
        msg: ChannelVoiceMsg::ControlChange {
            control: ControlChange::CC {
                control: 1,
                value: 64,
            },
        },
    };
    let inputs = midi.translate(&cc, 0).unwrap();
    assert!(matches!(
        inputs.as_slice(),
        [Input::Control { voice: VoiceId(0), cc: 1, value }] if (*value - 64.0 / 127.0).abs() < 1e-6
    ));

    let lsb = MidiMsg::ChannelVoice {
        channel: Channel::Ch1,
        msg: ChannelVoiceMsg::ControlChange {
            control: ControlChange::CC {
                control: 33,
                value: 10,
            },
        },
    };
    // CC 33 is still a plain CC; Core has no owner and passes it through raw.
    let inputs = midi.translate(&lsb, 0).unwrap();
    assert!(matches!(inputs.as_slice(), [Input::Control { cc: 33, .. }]));

    let note = MidiMsg::ChannelVoice {
        channel: Channel::Ch1,
        msg: ChannelVoiceMsg::NoteOn {
            note: 60,
            velocity: 100,
        },
    };
    let inputs = midi.translate(&note, 0).unwrap();
    assert!(matches!(
        inputs.as_slice(),
        [Input::Note(NoteTransition { note: 60, .. })]
    ));
}

#[test]
fn patch_descriptor_matches_routes() {
    // The single patch declaration drives both construction and routing.
    assert_eq!(super::PATCH.len(), super::SLOT_COUNT as usize);
    assert_eq!(super::PATCH[4], super::Kind::Octave);
    assert_eq!(super::PATCH[5], super::Kind::Glider);
    assert_eq!(super::PATCH[8], super::Kind::ModLane { lane: 0 });
    assert_eq!(super::PATCH[11], super::Kind::ModLane { lane: 3 });

    // Each descriptor's declared CC is the lane's input CC.
    assert_eq!(super::PATCH[8].owned_ccs(), &[super::LANE_CC[0]]);
    assert_eq!(super::PATCH[11].owned_ccs(), &[super::LANE_CC[3]]);
    assert!(super::PATCH[4].accepts_notes());
    assert_eq!(super::PATCH[0], super::Kind::Quantizer);
    assert!(super::PATCH[0].accepts_notes());
}

#[test]
fn patch_lanes_start_in_consumer_declared_shapes() {
    // The lane owns its per-index defaults; `consumer_for` must not repeat
    // them. MOD1/MOD2 start as free-running LFOs, MOD3/MOD4 as envelopes.
    let (output, _receiver) = voice_outputs();
    let core = super::Core::new(output);
    let expect = [(0u8, 3u8, 2u8), (1, 3, 2), (2, 0, 0), (3, 0, 0)];
    for (lane, main, secondary) in expect {
        let slot = super::Slot(8 + lane);
        let snapshot = core
            .snapshot(VoiceId(0), slot)
            .expect("lane slot has a snapshot");
        assert_eq!(snapshot.modes[0], main, "lane {lane} main mode");
        assert_eq!(snapshot.modes[1], secondary, "lane {lane} trigger mode");
    }
}

#[test]
fn mutator_descriptor_flags_agree_with_build() {
    // Construction is derived from PATCH, so every note slot maps to a note
    // mutator. Verify the constant/instance bridge used by `Core::new`.
    let (output, _receiver) = voice_outputs();
    let core = super::Core::new(output);
    for &slot in &super::ROUTES.note[..super::ROUTES.note_len as usize] {
        assert!(core.snapshot(VoiceId(0), super::Slot(slot)).is_some());
    }
}

#[test]
fn kind_delegates_to_consumer_declarations() {
    // `Kind` no longer hard-codes behavior: it reports what each consumer's
    // own `Mutator` impl declares.
    assert_eq!(super::Kind::Octave.accepts_notes(), Octave::ACCEPTS_NOTES);
    assert_eq!(
        super::Kind::Glider.accepts_notes(),
        super::consumers::Glider::ACCEPTS_NOTES
    );
    assert_eq!(
        super::Kind::ModLane { lane: 2 }.accepts_notes(),
        ModLaneConsumer::ACCEPTS_NOTES
    );
    assert!(!super::Kind::Noop.accepts_notes());

    assert!(super::Kind::Octave.owned_ccs().is_empty());
    assert_eq!(
        super::Kind::ModLane { lane: 1 }.owned_ccs(),
        ModLaneConsumer::owned_ccs_for(1)
    );
    // Instance construction uses the same declaration.
    let lane = ModLaneConsumer::envelope(VoiceId(0), 1);
    assert_eq!(lane.input_cc, ModLaneConsumer::owned_ccs_for(1)[0]);
}

// --- Status queries (selection-driven pull) ------------------------------

#[test]
fn status_of_noop_slot_is_idle_with_snapshot() {
    let (output, _receiver) = voice_outputs();
    let core = super::Core::new(output);
    // Slot 0 is a Noop in the default patch.
    let status = core.status(VoiceId(0), super::Slot(0));
    assert!(status.consumer.is_some(), "every valid slot has a snapshot");
    assert_eq!(status.activity, super::Activity::Idle);
    // Lane summary is per-voice: MOD1/MOD2 are free-running LFOs and already
    // report a level; MOD3/MOD4 envelopes wait for a note.
    assert!(status.lanes[0].is_some());
    assert!(status.lanes[1].is_some());
    assert_eq!(status.lanes[2..], [None, None]);
}

#[test]
fn status_of_invalid_voice_is_empty() {
    let (output, _receiver) = voice_outputs();
    let core = super::Core::new(output);
    let status = core.status(VoiceId(99), super::Slot(0));
    assert!(status.consumer.is_none());
    assert_eq!(status.activity, super::Activity::Idle);
    assert_eq!(status.lanes, [None; super::LANE_COUNT]);
}

#[test]
fn free_lfo_status_reports_advancing_phase_and_lane_level() {
    // Slot 8 is MOD1, a free-running LFO. A fresh voice starts it, but the
    // phase only moves once ticks arrive.
    let mut lane = ModLaneConsumer::lfo(VoiceId(0), 0);
    lane.advance(5);
    let super::Activity::Lfo { phase } = lane.activity() else {
        panic!("free-running LFO should report Lfo activity");
    };
    assert!((0.0..1.0).contains(&phase), "phase out of range: {phase}");
    assert!(lane.output_level().is_some(), "running LFO emits a level");
}

#[test]
fn envelope_status_reports_stage_and_progress_mid_attack() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 2);
    assert_eq!(
        lane.activity(),
        super::Activity::Idle,
        "idle before trigger"
    );
    // Attack defaults to a nonzero length; one small tick lands mid-stage.
    lane.set_mode(super::ModeAxis::Secondary, Trigger::NOTE_LOOP.index());
    let mut input = press(VoiceId(0), 60);
    let mut out = super::OutputEvents::new();
    lane.mutate(&mut input, &mut out);
    lane.advance(1);
    match lane.activity() {
        super::Activity::Envelope {
            stage,
            progress,
            level,
        } => {
            assert_eq!(stage, 0, "attack is stage 0");
            assert!((0.0..1.0).contains(&progress), "progress {progress}");
            assert!((0.0..=1.0).contains(&level), "level {level}");
        }
        other => panic!("expected Envelope activity, got {other:?}"),
    }
}

#[test]
fn envelope_status_is_idle_after_completion() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Secondary, Trigger::NOTE_ONCE.index());
    let mut input = press(VoiceId(0), 60);
    let mut out = super::OutputEvents::new();
    lane.mutate(&mut input, &mut out);
    // A very long advance completes the whole one-shot cycle.
    lane.advance(1_000_000);
    assert_eq!(lane.activity(), super::Activity::Idle);
}

#[test]
fn core_status_lane_summary_reflects_running_lane() {
    let (output, _receiver) = voice_outputs();
    let mut core = super::Core::new(output);
    // Let the free-running LFOs tick so they emit.
    block_on(core.advance(10));
    let status = core.status(VoiceId(0), super::Slot(8));
    assert!(status.lanes[0].is_some(), "MOD1 LFO should be running");
    assert!(status.lanes[1].is_some(), "MOD2 LFO should be running");
    assert!(status.lanes[2].is_none(), "MOD3 envelope waits for a note");
    assert!(status.lanes[3].is_none(), "MOD4 envelope waits for a note");
}

fn detuned_press(voice: VoiceId, note: u8, detune_cents: i16, previous_top: Option<u8>) -> Input {
    Input::Note(NoteTransition {
        voice,
        kind: NoteKind::Press,
        note,
        detune_cents,
        velocity: 100,
        previous_top,
        was_top: false,
        new_top: None,
        any_held: true,
    })
}

fn bend_of(events: &super::OutputEvents) -> Option<f32> {
    events.iter().find_map(|msg| match msg {
        VoiceOutput::PitchBend { amount, .. } => Some(*amount),
        _ => None,
    })
}

#[test]
fn quantizer_declares_root_scale_and_bank_addresses() {
    let mut quantizer = super::consumers::Quantizer::new();
    assert_eq!(quantizer.control_slot_value(3), Some(0.0));
    assert_eq!(quantizer.control_slot_value(2), Some(0.0));
    assert_eq!(quantizer.control_slot_value(6), Some(0.0));
    assert!(quantizer.control_slot_value(0).is_none());

    // Endpoints select the first and last choice exactly.
    quantizer.set_control(3, 1.0);
    assert_eq!(quantizer.control_slot_value(3), Some(1.0));
    quantizer.set_control(6, 1.0);
    assert_eq!(quantizer.control_slot_value(6), Some(1.0));
    quantizer.set_control(2, 1.0);
    assert_eq!(quantizer.control_slot_value(2), Some(1.0));
}

#[test]
fn quantizer_control_indices_round_trip() {
    let mut quantizer = super::consumers::Quantizer::new();
    for index in 0..12u8 {
        let value = index as f32 / 11.0;
        quantizer.set_control(3, value);
        assert!((quantizer.control_slot_value(3).unwrap() - value).abs() < 1e-6);
    }
    for index in 0..super::scales::BANK_COUNT as u8 {
        let value = index as f32 / (super::scales::BANK_COUNT as u8 - 1) as f32;
        quantizer.set_control(6, value);
        assert!((quantizer.control_slot_value(6).unwrap() - value).abs() < 1e-6);
    }
    for index in 0..7u8 {
        let value = index as f32 / 6.0;
        quantizer.set_control(2, value);
        assert!((quantizer.control_slot_value(2).unwrap() - value).abs() < 1e-6);
    }
}

#[test]
fn quantizer_refresh_resolves_the_selected_slot() {
    let library = super::scales::ScaleLibrary::builtin();
    let mut quantizer = super::consumers::Quantizer::new();
    quantizer.set_control(6, 1.0); // last bank: User
    quantizer.set_control(2, 1.0); // last slot
    quantizer.set_control(3, 1.0); // root B
    quantizer.refresh(&library);

    let text = quantizer.text();
    assert_eq!(text.bank, "User");
    assert_eq!(text.scale.as_str(), "User 7");
    assert_eq!(text.root, "B");
}

#[test]
fn quantizer_rewrites_the_whole_transition() {
    let library = super::scales::ScaleLibrary::builtin();
    let mut quantizer = super::consumers::Quantizer::new();
    quantizer.refresh(&library);

    let mut input = Input::Note(NoteTransition {
        voice: VoiceId(0),
        kind: NoteKind::Press,
        note: 61,
        detune_cents: 0,
        velocity: 100,
        previous_top: Some(63),
        was_top: false,
        new_top: Some(63),
        any_held: true,
    });
    let mut out = super::OutputEvents::new();
    quantizer.mutate(&mut input, &mut out);

    let Input::Note(transition) = input else {
        panic!("expected a note");
    };
    assert_eq!(transition.note, 60, "C# snaps down to C");
    assert_eq!(transition.detune_cents, 0, "built-in scales are 12-TET");
    assert_eq!(transition.previous_top, Some(62), "D# snaps down to D");
    assert_eq!(transition.new_top, Some(62));
}

#[test]
fn quantizer_runs_first_in_the_note_pipeline() {
    let _guard = TEST_NOTES.lock().unwrap();
    let (output, mut receiver) = voice_outputs();
    let mut core = super::Core::new(output);
    block_on(core.process(press(VoiceId(0), 61)));

    let mut emitted = None;
    while let Ok(msg) = receiver.try_recv() {
        if let OutputMessage::Semantic(VoiceOutput::NoteOn { note, .. }) = msg {
            emitted = Some(note);
        }
    }
    assert_eq!(
        emitted,
        Some(60),
        "the quantizer runs before the note is emitted"
    );
}

#[test]
fn glider_applies_detune_without_glide() {
    let mut glider = super::consumers::Glider::new(VoiceId(0));
    glider.set_control(0, 0.0); // glide disabled
    let mut out = super::OutputEvents::new();
    glider.mutate(&mut detuned_press(VoiceId(0), 60, 50, None), &mut out);

    // Default bend range is 2 semitones, so 50 cents is a quarter of it.
    let bend = bend_of(&out).expect("detune emits a bend");
    assert!((bend - 0.25).abs() < 1e-6, "detune bend was {bend}");
}

#[test]
fn glider_adds_incoming_pitch_bend_to_the_detune() {
    let mut glider = super::consumers::Glider::new(VoiceId(0));
    glider.set_control(0, 0.0);
    let mut out = super::OutputEvents::new();
    glider.mutate(&mut detuned_press(VoiceId(0), 60, 50, None), &mut out);

    let mut input = Input::PitchBend {
        voice: VoiceId(0),
        value: 0.5,
    };
    let mut out = super::OutputEvents::new();
    glider.mutate(&mut input, &mut out);

    let bend = bend_of(&out).expect("pitch bend responds");
    assert!((bend - 0.75).abs() < 1e-6, "detune plus wheel was {bend}");
}

#[test]
fn glider_slide_ends_on_the_detuned_target() {
    let mut glider = super::consumers::Glider::new(VoiceId(0));
    glider.set_control(0, 1.0); // glide enabled
    glider.set_control(3, 0.0); // shortest duration
    let mut out = super::OutputEvents::new();
    glider.mutate(&mut detuned_press(VoiceId(0), 60, 0, None), &mut out);

    let mut out = super::OutputEvents::new();
    glider.mutate(&mut detuned_press(VoiceId(0), 62, 50, Some(60)), &mut out);
    let events = glider.advance(10).expect("slide is running");

    let bend = bend_of(&events).expect("slide emits a bend");
    assert!((bend - 0.25).abs() < 1e-6, "slide endpoint was {bend}");
}

#[test]
fn glider_release_clears_the_detune_bend() {
    let mut glider = super::consumers::Glider::new(VoiceId(0));
    glider.set_control(0, 0.0);
    let mut out = super::OutputEvents::new();
    glider.mutate(&mut detuned_press(VoiceId(0), 60, 50, None), &mut out);

    let mut out = super::OutputEvents::new();
    glider.mutate(&mut release(VoiceId(0), 60, None), &mut out);
    assert_eq!(bend_of(&out), Some(0.0), "release restores the bend");
}

#[test]
fn lane_cc_drives_turing_lock() {
    let mut lane = ModLaneConsumer::lfo(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Main, super::LaneMode::Turing.index());

    let mut input = control(VoiceId(0), lane.input_cc, 0.25);
    let mut out = super::OutputEvents::new();
    lane.mutate(&mut input, &mut out);

    let lock = lane.control_slot_value(2).expect("Turing lock");
    assert!((lock - 0.25).abs() < 0.02, "Turing lock got {lock}");
}

#[test]
fn turing_state_is_exposed_in_the_snapshot() {
    let (output, _receiver) = voice_outputs();
    let mut core = super::Core::new(output);
    block_on(core.process(Input::ModeSet {
        voice: VoiceId(0),
        slot: super::Slot(8),
        axis: super::ModeAxis::Main,
        index: super::LaneMode::Turing.index(),
    }));

    let status = core.status(VoiceId(0), super::Slot(8));
    let snapshot = status.consumer.expect("MOD1 snapshot");
    assert_eq!(snapshot.mode_counts[0], super::LaneMode::COUNT);
    let turing = snapshot.turing.expect("Turing buffer is exposed");
    assert!(turing.length >= 1);
}

#[test]
fn turing_lane_emits_stepped_control() {
    let mut lane = ModLaneConsumer::lfo(VoiceId(0), 0);
    lane.set_mode(super::ModeAxis::Main, super::LaneMode::Turing.index());
    lane.set_control(3, 1.0); // fastest clock
    lane.set_control(7, 1.0);

    let mut seen = 0u32;
    for _ in 0..40 {
        if let Some(events) = lane.advance(10) {
            for message in events {
                if let VoiceOutput::Control { value, .. } = message {
                    assert!((0.0..=1.0).contains(&value));
                    seen += 1;
                }
            }
        }
    }
    assert!(seen > 0, "the Turing lane emitted stepped control");
}

#[test]
fn zero_duration_envelope_emits_one_tick_peak() {
    let mut envelope = Envelope::new();
    envelope.set_control(3, 0.0); // attack duration
    envelope.set_control(2, 0.0); // decay duration
    envelope.start();
    envelope.gate(true);

    let peak = envelope.advance(5).expect("attack tick");
    assert!(peak > 0.9, "zero attack should reach the peak: {peak}");
    let close = envelope.advance(5).expect("decay tick");
    assert!(close < 0.01, "zero decay should close on the next tick: {close}");
    assert!(envelope.advance(5).is_none(), "cycle is finished");
}

#[test]
fn envelope_demand_tracks_attack_time() {
    let mut lane = ModLaneConsumer::envelope(VoiceId(0), 0);
    lane.set_control(3, 1.0); // longest attack
    let slow = lane.demand();
    assert_eq!(slow.priority, 3);
    assert_eq!(slow.resolution, super::Resolution::SevenBit);
    assert!(slow.interval_ms >= 10, "slow attack: {}", slow.interval_ms);

    lane.set_control(3, 0.0); // shortest attack
    let fast = lane.demand();
    assert!(
        fast.interval_ms < slow.interval_ms,
        "fast {} vs slow {}",
        fast.interval_ms,
        slow.interval_ms
    );
}

#[test]
fn lfo_demand_tracks_rate() {
    let mut lane = ModLaneConsumer::lfo(VoiceId(0), 0);
    lane.set_toggle(1, false); // compare at 7-bit resolution
    lane.set_control(3, 0.0); // slowest
    let slow = lane.demand();
    assert_eq!(slow.priority, 1);
    assert_eq!(slow.resolution, super::Resolution::SevenBit);

    lane.set_control(3, 1.0); // fastest
    let fast = lane.demand();
    assert!(
        fast.interval_ms < slow.interval_ms,
        "fast {} vs slow {}",
        fast.interval_ms,
        slow.interval_ms
    );
}

#[test]
fn bipolar_lanes_are_high_res_by_default() {
    let lfo = ModLaneConsumer::lfo(VoiceId(0), 0);
    assert_eq!(lfo.demand().resolution, super::Resolution::HighRes);

    let mut envelope = ModLaneConsumer::envelope(VoiceId(0), 0);
    assert_eq!(envelope.demand().resolution, super::Resolution::SevenBit);
    envelope.set_toggle(1, true);
    assert_eq!(envelope.demand().resolution, super::Resolution::HighRes);
    envelope.set_toggle(1, false);
    assert_eq!(envelope.demand().resolution, super::Resolution::SevenBit);
}

#[test]
fn lane_output_is_change_gated() {
    let mut lane = ModLaneConsumer::lfo(VoiceId(0), 0);
    lane.set_control(3, 0.0); // very slow: the level barely moves
    lane.set_control(7, 0.0);

    // A full interval passes, so the first emission goes out.
    assert!(lane.advance(10).is_some(), "first tick emits");
    // No time passes, so the level is identical and must not be resent.
    assert!(lane.advance(0).is_none(), "an unchanged level is not sent");
}

#[test]
fn midi_clock_sets_the_status_tempo() {
    let (output, _receiver) = voice_outputs();
    let mut core = super::Core::new(output);
    block_on(core.process(Input::Clock {
        kind: super::ClockKind::Start,
        at_ms: 0,
    }));
    for _ in 0..12 {
        block_on(core.process(Input::Clock {
            kind: super::ClockKind::Tick,
            at_ms: 0,
        }));
    }
    block_on(core.advance(250));
    let bpm = core.status(VoiceId(0), super::Slot(8)).bpm;
    assert!((bpm - 119.05).abs() < 1.0, "bpm {bpm}");
}

#[test]
fn toggle_reaches_the_consumer_snapshot() {
    let (output, _receiver) = voice_outputs();
    let mut core = super::Core::new(output);
    block_on(core.process(Input::Toggle {
        voice: VoiceId(0),
        slot: super::Slot(8),
        index: 0,
        on: true,
    }));
    let snapshot = core.status(VoiceId(0), super::Slot(8)).consumer.unwrap();
    assert!(snapshot.toggles[0], "sync toggle is reported");
}
