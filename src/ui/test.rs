use crate::core::VoiceId;
use crate::core::consumers::envelope::EnvelopeMode;
use crate::ui::{Controller, Section, Selection, UiEvent};
use futures::executor::block_on;
use rtic_sync::signal::Signal;

fn snapshot(controls: [Option<f32>; 8]) -> crate::core::ConsumerSnapshot {
    crate::core::ConsumerSnapshot {
        kind: crate::core::Kind::ModLane { lane: 0 },
        controls,
        modes: [0, 0],
        mode_counts: [3, 0],
        text: None,
        turing: None,
    }
}

fn status(consumer: Option<crate::core::ConsumerSnapshot>) -> crate::core::Status {
    crate::core::Status {
        consumer,
        activity: crate::core::Activity::Idle,
        lanes: [None; crate::core::LANE_COUNT],
    }
}

fn snapshot_with_mode(mode: u8, mode_count: u8) -> crate::core::ConsumerSnapshot {
    let mut snapshot = snapshot([None; 8]);
    snapshot.modes[0] = mode;
    snapshot.mode_counts[0] = mode_count;
    snapshot
}

fn controller() -> Controller {
    let (writer, _) = Box::leak(Box::new(Signal::new())).split();
    Controller::new(writer)
}

fn controller_with_reader() -> (
    Controller,
    rtic_sync::signal::SignalReader<'static, crate::ui::DisplaySnapshot>,
) {
    let (writer, reader) = Box::leak(Box::new(Signal::new())).split();
    let ui = Controller::new(writer);
    (ui, reader)
}

#[test]
fn default_selection_opens_on_mod1() {
    let ui = controller();
    assert_eq!(ui.selected().voice, VoiceId(0));
    assert_eq!(ui.selected().section, Section::Modulation);
    assert_eq!(ui.selected().lane, 0, "should open on MOD1");
    assert_eq!(ui.selected(), Selection::default());
}

#[test]
fn publish_writes_only_when_the_display_changes() {
    let (mut ui, mut reader) = controller_with_reader();
    let target = snapshot([Some(0.5), None, None, None, None, None, None, None]);

    ui.publish(status(Some(target)));
    assert!(reader.try_read().is_some());

    ui.publish(status(Some(target)));
    assert!(reader.try_read().is_none());

    ui.publish(status(Some(snapshot([
        Some(0.25),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    ]))));
    assert!(reader.try_read().is_some());
}

#[test]
fn slot_bridge_round_trips_sections_and_lanes() {
    for section in Section::ALL {
        for lane in 0..4 {
            let slot = crate::core::Slot::of(section, lane);
            assert_eq!(slot.section(), section);
            assert_eq!(slot.lane(), lane);
            let selection = Selection {
                voice: VoiceId(0),
                section,
                lane,
            };
            assert_eq!(selection.slot(), slot);
        }
    }
}

#[test]
fn publish_reports_the_three_selection_axes() {
    let (mut ui, mut reader) = controller_with_reader();
    ui.publish(status(None));
    let display = reader.try_read().expect("publishes");
    assert_eq!(display.track, 0);
    assert_eq!(display.voice, 0);
    assert_eq!(display.section, Section::Modulation);
    assert_eq!(display.lane, 0);
}

#[test]
fn encoder_hold_and_button_release_switches_only_the_voice() {
    let mut ui = controller();
    // Start on MOD3 so the assertion can tell a preserved lane from the old
    // hardcoded reset.
    ui.handle(
        UiEvent::Button {
            index: 2,
            pressed: true,
        },
        None,
    );
    ui.handle(
        UiEvent::Button {
            index: 2,
            pressed: false,
        },
        None,
    );
    assert_eq!(ui.selected().lane, 2);

    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    ui.handle(
        UiEvent::Button {
            index: 1,
            pressed: true,
        },
        None,
    );
    assert_eq!(ui.selected().voice, VoiceId(0));
    ui.handle(
        UiEvent::Button {
            index: 1,
            pressed: false,
        },
        None,
    );

    assert_eq!(
        ui.selected(),
        Selection {
            voice: VoiceId(1),
            section: Section::Modulation,
            lane: 2,
        }
    );
}

#[test]
fn each_axis_changes_independently() {
    // Start from a non-default selection so a reset is visible: V2, MOD lane 2.
    let mut ui = controller();
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    ui.handle(
        UiEvent::Button {
            index: 1,
            pressed: true,
        },
        None,
    );
    ui.handle(
        UiEvent::Button {
            index: 1,
            pressed: false,
        },
        None,
    );
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    assert_eq!(ui.selected().voice, VoiceId(1));
    assert_eq!(ui.selected().section, Section::Modulation);

    // Move to RSV lane 3.
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    assert_eq!(ui.selected().section, Section::Reserved);
    ui.handle(
        UiEvent::Button {
            index: 2,
            pressed: true,
        },
        None,
    );
    ui.handle(
        UiEvent::Button {
            index: 2,
            pressed: false,
        },
        None,
    );
    let before = ui.selected();
    assert_eq!(before.section, Section::Reserved);
    assert_eq!(before.lane, 2);

    // Voice: only the voice moves.
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    ui.handle(
        UiEvent::Button {
            index: 0,
            pressed: true,
        },
        None,
    );
    ui.handle(
        UiEvent::Button {
            index: 0,
            pressed: false,
        },
        None,
    );
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    assert_eq!(ui.selected().voice, VoiceId(0));
    assert_eq!(
        ui.selected().section,
        before.section,
        "voice switch moved the section"
    );
    assert_eq!(
        ui.selected().lane,
        before.lane,
        "voice switch moved the lane"
    );

    // Section: only the section moves; the lane index is preserved.
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    assert_eq!(ui.selected().section, Section::Sequencing);
    assert_eq!(
        ui.selected().lane,
        before.lane,
        "section cycle moved the lane"
    );
    assert_eq!(
        ui.selected().voice,
        VoiceId(0),
        "section cycle moved the voice"
    );

    // Lane: only the lane moves.
    let section = ui.selected().section;
    ui.handle(
        UiEvent::Button {
            index: 3,
            pressed: true,
        },
        None,
    );
    ui.handle(
        UiEvent::Button {
            index: 3,
            pressed: false,
        },
        None,
    );
    assert_eq!(ui.selected().lane, 3);
    assert_eq!(
        ui.selected().section,
        section,
        "lane switch moved the section"
    );
    assert_eq!(
        ui.selected().voice,
        VoiceId(0),
        "lane switch moved the voice"
    );
}

#[test]
fn lane_button_without_modifier_selects_lane() {
    let mut ui = controller();
    ui.handle(
        UiEvent::Button {
            index: 3,
            pressed: true,
        },
        None,
    );
    ui.handle(
        UiEvent::Button {
            index: 3,
            pressed: false,
        },
        None,
    );
    assert_eq!(
        ui.selected(),
        Selection {
            voice: VoiceId(0),
            section: Section::Modulation,
            lane: 3,
        }
    );
}

#[test]
fn slider_after_voice_selection_targets_the_new_voice() {
    let mut ui = controller();
    let _ = ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    let _ = ui.handle(
        UiEvent::Button {
            index: 1,
            pressed: true,
        },
        None,
    );
    let _ = ui.handle(
        UiEvent::Button {
            index: 1,
            pressed: false,
        },
        None,
    );
    assert_eq!(ui.selected().voice, VoiceId(1));

    let updates = ui.handle(
        UiEvent::Slider {
            index: 0,
            value: u16::MAX,
        },
        None,
    );
    assert!(matches!(
        updates.first(),
        Some(crate::core::Input::ControlUpdate {
            voice: VoiceId(1),
            slot: crate::core::Slot(8),
            ..
        })
    ));
}

#[test]
fn encoder_wraps_the_mode_index_in_the_ui() {
    let mut ui = controller();
    // Mode 2 of 3, incrementing wraps to 0.
    let at_last = snapshot_with_mode(2, 3);
    let updates = ui.handle(UiEvent::Encoder { increment: true }, Some(at_last));
    assert!(matches!(
        updates.first(),
        Some(crate::core::Input::ModeSet {
            voice: VoiceId(0),
            slot: crate::core::Slot(8),
            axis: crate::core::ModeAxis::Main,
            index: 0
        })
    ));

    // Mode 0, decrementing wraps to the last index.
    let at_first = snapshot_with_mode(0, 3);
    let updates = ui.handle(UiEvent::Encoder { increment: false }, Some(at_first));
    assert!(matches!(
        updates.first(),
        Some(crate::core::Input::ModeSet {
            axis: crate::core::ModeAxis::Main,
            index: 2,
            ..
        })
    ));
}

#[test]
fn encoder_does_nothing_for_consumers_without_modes() {
    let mut ui = controller();
    let no_modes = snapshot_with_mode(0, 0);
    let updates = ui.handle(UiEvent::Encoder { increment: true }, Some(no_modes));
    assert!(updates.is_empty());
}

#[test]
fn slider_pickup_uses_previous_physical_position() {
    let mut ui = controller();
    let target = snapshot([Some(0.5), None, None, None, None, None, None, None]);

    // Start far from the target so the first move is filtered out.
    let blocked = ui.handle(UiEvent::Slider { index: 0, value: 0 }, Some(target));
    assert!(blocked.is_empty());

    // Cross the target between samples; the edit should be accepted.
    let accepted = ui.handle(
        UiEvent::Slider {
            index: 0,
            value: u16::MAX,
        },
        Some(target),
    );
    assert!(matches!(
        accepted.first(),
        Some(crate::core::Input::ControlUpdate {
            voice: VoiceId(0),
            slot: crate::core::Slot(8),
            control: 0,
            ..
        })
    ));
}

#[test]
fn alternate_slider_bank_addresses_the_second_bank() {
    let mut ui = controller();
    let _ = ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    let target = snapshot([None, None, None, None, None, None, Some(0.5), Some(0.5)]);

    // Slider 2 and 3 in the alternate bank are addresses 6 and 7.
    let decay = ui.handle(UiEvent::Slider { index: 2, value: 0 }, Some(target));
    assert!(matches!(
        decay.first(),
        Some(crate::core::Input::ControlUpdate { control: 6, .. })
    ));

    let attack = ui.handle(UiEvent::Slider { index: 3, value: 0 }, Some(target));
    assert!(matches!(
        attack.first(),
        Some(crate::core::Input::ControlUpdate { control: 7, .. })
    ));

    // Address 5 is an ordinary address too; whether it aliases a parameter is
    // the consumer's business. With no target it bypasses pickup.
    let alias = ui.handle(
        UiEvent::Slider { index: 1, value: 0 },
        Some(snapshot([None; 8])),
    );
    assert!(matches!(
        alias.first(),
        Some(crate::core::Input::ControlUpdate { control: 5, .. })
    ));
}

#[test]
fn slider_addresses_do_not_depend_on_consumer_mode() {
    let mut ui = controller();
    // Main mode 3 is the LFO shape. The UI must not remap sliders for it:
    // slider 2 in the normal bank is address 2 whatever the mode is.
    let snap = snapshot_with_mode(3, 5);
    let update = ui.handle(UiEvent::Slider { index: 2, value: 0 }, Some(snap));
    assert!(matches!(
        update.first(),
        Some(crate::core::Input::ControlUpdate { control: 2, .. })
    ));
}

#[test]
fn usb_status_publishes_without_changing_selection() {
    let mut ui = controller();
    let updates = ui.handle(UiEvent::UsbConnection { connected: true }, None);
    assert!(updates.is_empty());
    assert_eq!(ui.selected(), Selection::default());
}

#[test]
fn envelope_mode_indices_round_trip() {
    for mode in [EnvelopeMode::Ad, EnvelopeMode::Ar, EnvelopeMode::Adsr] {
        assert_eq!(EnvelopeMode::from_index(mode.index()), mode);
    }
}

#[test]
fn idle_encoder_click_cycles_sections() {
    let mut ui = controller();
    assert_eq!(ui.selected().section, Section::Modulation);
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    assert_eq!(ui.selected().section, Section::Reserved);
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    assert_eq!(ui.selected().section, Section::Sequencing);
}

#[test]
fn chorded_encoder_click_does_not_cycle_sections() {
    let mut ui = controller();
    let before = ui.selected().section;
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    ui.handle(
        UiEvent::Button {
            index: 0,
            pressed: true,
        },
        None,
    );
    ui.handle(
        UiEvent::Button {
            index: 0,
            pressed: false,
        },
        None,
    );
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    assert_eq!(ui.selected().section, before, "a chord must not cycle");
}

#[test]
fn slot_button_selects_within_current_section() {
    let mut ui = controller();
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    let section = ui.selected().section;
    ui.handle(
        UiEvent::Button {
            index: 2,
            pressed: true,
        },
        None,
    );
    ui.handle(
        UiEvent::Button {
            index: 2,
            pressed: false,
        },
        None,
    );
    assert_eq!(ui.selected().lane, 2);
    assert_eq!(ui.selected().section, section);
}

#[test]
fn encoder_held_targets_the_secondary_axis() {
    let mut ui = controller();
    // Hold the encoder (Shift), then turn: secondary axis.
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    let mut snap = snapshot_with_mode(0, 4);
    snap.modes[1] = 0;
    snap.mode_counts[1] = 3;
    let updates = ui.handle(UiEvent::Encoder { increment: true }, Some(snap));
    assert!(matches!(
        updates.first(),
        Some(crate::core::Input::ModeSet {
            axis: crate::core::ModeAxis::Secondary,
            index: 1,
            ..
        })
    ));
}

#[test]
fn secondary_turn_does_not_cycle_section_on_release() {
    let mut ui = controller();
    // Hold encoder, turn (secondary), release: section must be unchanged.
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    let mut snap = snapshot_with_mode(0, 4);
    snap.mode_counts[1] = 3;
    ui.handle(UiEvent::Encoder { increment: true }, Some(snap));
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    assert_eq!(ui.selected().section, Section::Modulation);
}

#[test]
fn slider_move_while_held_does_not_cycle_section_on_release() {
    let mut ui = controller();
    ui.handle(UiEvent::EncoderClick { pressed: true }, None);
    // Move a slider while the modifier is held (alternate bank).
    let snap = snapshot([None; 8]);
    ui.handle(
        UiEvent::Slider {
            index: 0,
            value: u16::MAX,
        },
        Some(snap),
    );
    ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    assert_eq!(ui.selected().section, Section::Modulation);
}

#[test]
fn snapshot_maps_main_mode_four_to_passthrough() {
    let mut snap = snapshot_with_mode(4, 5);
    snap.kind = crate::core::Kind::ModLane { lane: 0 };
    // Snapshot mapping lives behind `Controller::handle`, so exercise it via
    // the public model path the controller uses.
    let model = crate::ui::snapshot::model_for_tests(&snap).unwrap();
    let crate::ui::UiModel::ModTrigger(mod_trigger) = model else {
        panic!("expected a modulation lane model");
    };
    assert_eq!(mod_trigger.name, "Passthrough");
    assert_eq!(mod_trigger.shape, crate::ui::ShapeUi::Passthrough);
}

#[test]
fn snapshot_maps_main_mode_three_to_lfo() {
    let mut snap = snapshot_with_mode(3, 5);
    snap.kind = crate::core::Kind::ModLane { lane: 0 };
    let model = crate::ui::snapshot::model_for_tests(&snap).unwrap();
    let crate::ui::UiModel::ModTrigger(mod_trigger) = model else {
        panic!("expected a modulation lane model");
    };
    assert_eq!(mod_trigger.name, "LFO");
    assert!(matches!(mod_trigger.shape, crate::ui::ShapeUi::Lfo(_)));
}

#[test]
fn lfo_model_reads_parameters_by_physical_address() {
    let mut snap = snapshot_with_mode(3, 5);
    snap.kind = crate::core::Kind::ModLane { lane: 0 };
    let norm = |value: f32| Some(value / 127.0);
    // Addresses: 0 depth, 2 shape, 3 speed, 4 offset, 6 phase, 7 speed×.
    snap.controls = [
        norm(127.0),
        None,
        norm(64.0),
        norm(32.0),
        norm(16.0),
        None,
        norm(96.0),
        norm(48.0),
    ];
    let model = crate::ui::snapshot::model_for_tests(&snap).unwrap();
    let crate::ui::UiModel::ModTrigger(mod_trigger) = model else {
        panic!("expected a modulation lane model");
    };
    let crate::ui::ShapeUi::Lfo(params) = mod_trigger.shape else {
        panic!("expected an LFO shape");
    };
    assert_eq!(params.depth, 127);
    assert_eq!(params.shape, 64);
    assert_eq!(params.speed, 32);
    assert_eq!(params.offset, 16);
    assert_eq!(params.phase, 96);
    assert_eq!(params.speed_mult, 48);
}

#[test]
fn envelope_model_reads_curves_by_physical_address() {
    let mut snap = snapshot_with_mode(0, 5);
    snap.kind = crate::core::Kind::ModLane { lane: 0 };
    let norm = |value: f32| Some(value / 127.0);
    // Addresses: 0 release, 1 sustain, 2 decay, 3 attack, 4 release curve,
    // 6 decay curve, 7 attack curve.
    snap.controls = [
        norm(0.0),
        norm(1.0),
        norm(2.0),
        norm(3.0),
        norm(4.0),
        None,
        norm(6.0),
        norm(7.0),
    ];
    let model = crate::ui::snapshot::model_for_tests(&snap).unwrap();
    let crate::ui::UiModel::ModTrigger(mod_trigger) = model else {
        panic!("expected a modulation lane model");
    };
    let crate::ui::ShapeUi::Envelope(params) = mod_trigger.shape else {
        panic!("expected an envelope shape");
    };
    assert_eq!(params.release.duration, 0);
    assert_eq!(params.sustain, 1);
    assert_eq!(params.decay.duration, 2);
    assert_eq!(params.attack.duration, 3);
    assert_eq!(params.release.curve, 4);
    assert_eq!(params.decay.curve, 6);
    assert_eq!(params.attack.curve, 7);
}

#[test]
fn playhead_maps_lfo_phase_onto_the_plot() {
    let model = crate::ui::UiModel::ModTrigger(crate::ui::ModTriggerUi {
        name: "LFO",
        trigger: crate::core::Trigger::FREE_LOOP,
        shape: crate::ui::ShapeUi::Lfo(crate::core::LfoParams::INITIAL),
    });
    let head = crate::ui::snapshot::playhead(&model, crate::core::Activity::Lfo { phase: 0.25 })
        .expect("LFO has a playhead");
    assert!((head.x - 0.25).abs() < f32::EPSILON);
    assert!((0.0..=1.0).contains(&head.y));
}

#[test]
fn snapshot_maps_quantizer_text_to_its_model() {
    let mut snap = snapshot([None; 8]);
    snap.kind = crate::core::Kind::Quantizer;
    snap.text = Some(crate::core::QuantizerText {
        root: "C",
        bank: "Harmonic Minor",
        bank_short: "Harm min",
        scale: crate::core::FixedName::new("Phrygian Dominant"),
        scale_short: crate::core::FixedName::new("Phryg dom"),
        notes: 0b0000_1010_1011,
        root_pc: 0,
        microtonal: false,
    });

    let model = crate::ui::snapshot::model_for_tests(&snap).expect("quantizer model");
    let crate::ui::UiModel::Quantizer(quantizer) = model else {
        panic!("expected a quantizer model");
    };
    assert_eq!(quantizer.root, "C");
    assert_eq!(quantizer.bank_short, "Harm min");
    assert_eq!(quantizer.scale_short.as_str(), "Phryg dom");
    assert!(quantizer.notes & 1 != 0);
    assert!(!quantizer.microtonal);
}

#[test]
fn snapshot_maps_turing_cv_history() {
    let mut snap = snapshot([None; 8]);
    snap.kind = crate::core::Kind::ModLane { lane: 0 };
    snap.modes = [crate::core::LaneMode::Turing.index(), 0];
    snap.mode_counts = [crate::core::LaneMode::COUNT, 0];
    let mut history = [0u8; crate::core::HISTORY_LEN];
    history[0] = 127;
    history[1] = 64;
    snap.turing = Some(crate::core::TuringState {
        register: 0b1010_1010,
        step: 2,
        length: 8,
        span: 127,
        bottom: 0,
        lock: 127,
        history,
        history_len: 2,
    });

    let model = crate::ui::snapshot::model_for_tests(&snap).expect("Turing model");
    let crate::ui::UiModel::ModTrigger(trigger) = model else {
        panic!("expected a modulation lane model");
    };
    assert_eq!(trigger.name, "TURING");
    let crate::ui::ShapeUi::Turing(params) = trigger.shape else {
        panic!("expected a Turing shape");
    };
    assert_eq!(params.history_len, 2);
    assert_eq!(params.history[0], 127);
    assert!(
        crate::ui::snapshot::playhead(&model, crate::core::Activity::Idle).is_none(),
        "the scrolling CV trace needs no dot"
    );
}

#[test]
fn turing_plot_puts_the_newest_sample_on_the_left() {
    let mut history = [0u8; crate::core::HISTORY_LEN];
    history[0] = 127;
    history[1] = 64;
    let shape = crate::ui::ShapeUi::Turing(crate::ui::TuringParams {
        history,
        history_len: 2,
        bottom: 0,
        span: 127,
        lock: 127,
        length: 8,
    });

    assert!((shape.level_at(0) - 1.0).abs() < 1e-6);
    assert!((shape.level_at(80) - 64.0 / 127.0).abs() < 1e-6);
    assert!((crate::ui::ShapeUi::Passthrough.level_at(0) - 0.5).abs() < 1e-6);
}

fn turing_snapshot() -> crate::core::ConsumerSnapshot {
    let mut snap = snapshot([Some(0.0); 8]);
    snap.kind = crate::core::Kind::ModLane { lane: 0 };
    snap.turing = Some(crate::core::TuringState {
        register: 0,
        step: 0,
        length: 8,
        span: 127,
        bottom: 0,
        lock: 127,
        history: [0; crate::core::HISTORY_LEN],
        history_len: 0,
    });
    snap
}

fn quantizer_snapshot() -> crate::core::ConsumerSnapshot {
    let mut snap = snapshot([Some(0.0); 8]);
    snap.kind = crate::core::Kind::Quantizer;
    snap
}

#[test]
fn quantizer_sliders_apply_without_pickup() {
    let mut ui = controller();
    // MOD -> RSV -> SEQ
    for _ in 0..2 {
        ui.handle(UiEvent::EncoderClick { pressed: true }, None);
        ui.handle(UiEvent::EncoderClick { pressed: false }, None);
    }
    assert_eq!(ui.selected().section, Section::Sequencing);

    let snap = quantizer_snapshot();

    // Slider 2 (index 2) -> scale address 2, even though the stored value is 0.
    let scale = ui.handle(
        UiEvent::Slider {
            index: 2,
            value: u16::MAX / 2,
        },
        Some(snap),
    );
    assert!(matches!(
        scale.first(),
        Some(crate::core::Input::ControlUpdate { control: 2, .. })
    ));

    // Slider 1 (index 3) -> root address 3.
    let root = ui.handle(
        UiEvent::Slider {
            index: 3,
            value: u16::MAX / 2,
        },
        Some(snap),
    );
    assert!(matches!(
        root.first(),
        Some(crate::core::Input::ControlUpdate { control: 3, .. })
    ));

    // Alt slider 2 -> bank address 6.
    ui.handle(UiEvent::EncoderClick { pressed: true }, Some(snap));
    let bank = ui.handle(UiEvent::Slider { index: 2, value: 0 }, Some(snap));
    ui.handle(UiEvent::EncoderClick { pressed: false }, Some(snap));
    assert!(matches!(
        bank.first(),
        Some(crate::core::Input::ControlUpdate { control: 6, .. })
    ));
}

#[test]
fn turing_length_slider_applies_without_pickup() {
    let mut ui = controller(); // opens on MOD1
    let snap = turing_snapshot();

    let up = ui.handle(UiEvent::Slider { index: 1, value: u16::MAX }, Some(snap));
    assert!(matches!(
        up.first(),
        Some(crate::core::Input::ControlUpdate { control: 1, .. })
    ));

    let down = ui.handle(UiEvent::Slider { index: 1, value: 0 }, Some(snap));
    assert!(matches!(
        down.first(),
        Some(crate::core::Input::ControlUpdate { control: 1, .. })
    ));
}

#[test]
fn turing_flip_percent_reaches_the_midpoint() {
    let params = |lock| crate::ui::TuringParams {
        history: [0; crate::core::HISTORY_LEN],
        history_len: 0,
        bottom: 0,
        span: 127,
        lock,
        length: 8,
    };
    assert_eq!(params(127).flip_percent(), 0);
    assert_eq!(params(0).flip_percent(), 100);
    assert_eq!(params(63).flip_percent(), 50);
    assert_eq!(params(64).flip_percent(), 50);
}
