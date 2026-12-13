//! Snapshot-to-display-model mapping.

use crate::core::{
    Activity, ConsumerSnapshot, EnvelopeMode, EnvelopeParams, Kind, LaneMode, LfoParams,
};

use super::envelope_plot::envelope_playhead_x;
use crate::ui::{GliderUi, MiniState, ModTriggerUi, OctaveUi, Playhead, ShapeUi, UiModel};

/// Rebuilds the LFO settings from the snapshot's controls.
fn lfo_params(snapshot: &ConsumerSnapshot) -> LfoParams {
    let mut params = LfoParams::INITIAL;
    for (slot, value) in snapshot.controls.iter().enumerate() {
        if let Some(value) = value {
            params.apply_control(slot as u8, *value);
        }
    }
    params
}

/// Rebuilds the envelope settings from the snapshot's controls.
fn envelope_params(snapshot: &ConsumerSnapshot, mode: LaneMode) -> EnvelopeParams {
    let mut params = EnvelopeParams {
        mode: EnvelopeMode::from_index(mode.index()),
        trigger: crate::core::Trigger::from_index(snapshot.modes[SECONDARY]),
        ..EnvelopeParams::INITIAL
    };
    for (slot, value) in snapshot.controls.iter().enumerate() {
        if let Some(value) = value {
            params.apply_control(slot as u8, *value);
        }
    }
    params
}

/// The compact state the lane bar draws for this consumer.
pub fn mini_state(snapshot: &ConsumerSnapshot) -> MiniState {
    match snapshot.kind {
        Kind::Noop => MiniState::Empty,
        Kind::Quantizer => MiniState::Text("SCL"),
        Kind::Octave => MiniState::Text("OCT"),
        Kind::Glider => MiniState::Text("GLD"),
        Kind::ModLane { .. } => match LaneMode::from_index(snapshot.modes[MAIN]) {
            LaneMode::Lfo => MiniState::Lfo {
                shape: lfo_params(snapshot).shape,
            },
            LaneMode::Turing => match snapshot.turing {
                Some(state) => MiniState::Turing {
                    register: state.register,
                    length: state.length,
                },
                None => MiniState::Text("TUR"),
            },
            LaneMode::Passthrough => MiniState::Text("THRU"),
            mode => {
                let params = envelope_params(snapshot, mode);
                MiniState::Envelope {
                    mode: params.mode,
                    attack: params.attack.duration,
                    decay: params.decay.duration,
                    sustain: params.sustain,
                    release: params.release.duration,
                }
            }
        },
    }
}

pub fn model(snapshot: &ConsumerSnapshot) -> Option<UiModel> {
    match snapshot.kind {
        Kind::Noop => None,
        Kind::Quantizer => snapshot.text.map(|text| {
            UiModel::Quantizer(crate::ui::QuantizerUi {
                root: text.root,
                bank_short: text.bank_short,
                scale_short: text.scale_short,
                notes: text.notes,
                root_pc: text.root_pc,
                microtonal: text.microtonal,
            })
        }),
        Kind::Octave => Some(UiModel::Octave(OctaveUi {
            shift: libm::roundf(snapshot.controls[0].unwrap_or(0.5).clamp(0.0, 1.0) * 84.0) as i8
                - 48,
        })),
        Kind::Glider => Some(UiModel::Glider(GliderUi {
            enabled: snapshot.controls[0].unwrap_or(0.0) >= 0.5,
            duration_ms: libm::roundf(snapshot.controls[3].unwrap_or(0.0) * 4000.0) as u32,
            bend_range_semitones: 1.0 + snapshot.controls[2].unwrap_or(0.0) * 23.0,
            note_on_velocity: libm::roundf(1.0 + snapshot.controls[1].unwrap_or(0.0) * 126.0) as u8,
        })),
        Kind::ModLane { .. } => {
            let mode = LaneMode::from_index(snapshot.modes[MAIN]);
            Some(UiModel::ModTrigger(ModTriggerUi {
                name: match mode {
                    LaneMode::Ad => "AD",
                    LaneMode::Ar => "AR",
                    LaneMode::Adsr => "ADSR",
                    LaneMode::Lfo => "LFO",
                    LaneMode::Passthrough => "Passthrough",
                    LaneMode::Turing => "TURING",
                },
                trigger: crate::core::Trigger::from_index(snapshot.modes[SECONDARY]),
                rate: if snapshot.toggles[0] {
                    match mode {
                        LaneMode::Lfo | LaneMode::Turing => Some(
                            crate::core::division_for(crate::core::to_u8(
                                snapshot.controls[3].unwrap_or(0.0),
                            ))
                            .label,
                        ),
                        _ => None,
                    }
                } else {
                    None
                },
                shape: match mode {
                    LaneMode::Passthrough => ShapeUi::Passthrough,
                    LaneMode::Lfo => ShapeUi::Lfo(lfo_params(snapshot)),
                    LaneMode::Turing => ShapeUi::Turing(crate::ui::TuringParams {
                        register: snapshot.turing.map_or(0, |state| state.register),
                        length: snapshot.turing.map_or(8, |state| state.length),
                        bottom: snapshot.turing.map_or(0, |state| state.bottom),
                        span: snapshot.turing.map_or(127, |state| state.span),
                        lock: snapshot.turing.map_or(127, |state| state.lock),
                    }),
                    _ => ShapeUi::Envelope(envelope_params(snapshot, mode)),
                },
            }))
        }
    }
}

/// Maps live activity onto the current model's plot.
///
/// Only the shapes that move get a playhead; the Turing plot is a scrolling
/// CV trace whose newest sample already sits at the left edge, so it needs no
/// dot.
pub fn playhead(model: &UiModel, activity: Activity) -> Option<Playhead> {
    let UiModel::ModTrigger(trigger) = model else {
        return None;
    };
    match (&trigger.shape, activity) {
        (ShapeUi::Lfo(params), Activity::Lfo { phase }) => {
            let phase = phase.clamp(0.0, 1.0);
            Some(Playhead {
                x: phase,
                y: params.level(phase).clamp(0.0, 1.0),
            })
        }
        (
            ShapeUi::Envelope(params),
            Activity::Envelope {
                stage,
                progress,
                level,
            },
        ) => Some(Playhead {
            x: envelope_playhead_x(params, stage, progress) / 127.0,
            y: level.clamp(0.0, 1.0),
        }),
        _ => None,
    }
}

/// Snapshot mode-array index of the Main axis.
const MAIN: usize = 0;
/// Snapshot mode-array index of the Secondary axis.
const SECONDARY: usize = 1;

/// Test hook: exposes the snapshot-to-model mapping.
#[cfg(test)]
pub(crate) fn model_for_tests(snapshot: &ConsumerSnapshot) -> Option<UiModel> {
    model(snapshot)
}
