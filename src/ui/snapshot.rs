use crate::core::{
    Activity, ConsumerSnapshot, EnvelopeMode, EnvelopeParams, EnvelopeStageParams, Kind, LaneMode,
    LfoParams,
};

use super::envelope_plot::envelope_playhead_x;
use crate::ui::{GliderUi, ModTriggerUi, OctaveUi, Playhead, ShapeUi, UiModel};

fn u8_value(value: Option<f32>) -> u8 {
    libm::roundf(value.unwrap_or(0.0).clamp(0.0, 1.0) * 127.0) as u8
}

fn stage(duration: Option<f32>, curve: Option<f32>) -> EnvelopeStageParams {
    EnvelopeStageParams {
        duration: u8_value(duration),
        curve: u8_value(curve),
    }
}

pub fn model(snapshot: &ConsumerSnapshot) -> Option<UiModel> {
    match snapshot.kind {
        Kind::Noop => None,
        Kind::Quantizer => snapshot.text.map(|text| {
            UiModel::Quantizer(crate::ui::QuantizerUi {
                root: text.root,
                bank: text.bank,
                scale: text.scale,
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
                    LaneMode::Passthrough => "Passthrough",
                    LaneMode::Lfo => "LFO",
                    LaneMode::Turing => "Turing",
                    _ => "Envelope",
                },
                trigger: crate::core::Trigger::from_index(snapshot.modes[SECONDARY]),
                shape: match mode {
                    LaneMode::Passthrough => ShapeUi::Passthrough,
                    LaneMode::Lfo => ShapeUi::Lfo(LfoParams {
                        speed: u8_value(snapshot.controls[3]),
                        shape: u8_value(snapshot.controls[2]),
                        depth: u8_value(snapshot.controls[0]),
                        speed_mult: u8_value(snapshot.controls[7]),
                        phase: u8_value(snapshot.controls[6]),
                        offset: u8_value(snapshot.controls[4]),
                    }),
                    LaneMode::Turing => ShapeUi::Turing(crate::ui::TuringParams {
                        register: snapshot.turing.map_or(0, |state| state.register),
                        step: snapshot.turing.map_or(0, |state| state.step),
                        length: snapshot.turing.map_or(8, |state| state.length),
                        span: u8_value(snapshot.controls[0]),
                        bottom: u8_value(snapshot.controls[4]),
                    }),
                    _ => ShapeUi::Envelope(EnvelopeParams {
                        attack: stage(snapshot.controls[3], snapshot.controls[7]),
                        decay: stage(snapshot.controls[2], snapshot.controls[6]),
                        sustain: u8_value(snapshot.controls[1]),
                        release: stage(snapshot.controls[0], snapshot.controls[4]),
                        mode: EnvelopeMode::from_index(mode.index()),
                        trigger: crate::core::Trigger::from_index(snapshot.modes[SECONDARY]),
                    }),
                },
            }))
        }
    }
}

/// Maps live activity onto the current model's plot.
///
/// Only the shape that is actually drawn gets a playhead; a glide model has no
/// plot, and a passthrough lane has no moving shape.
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
        (ShapeUi::Turing(_), Activity::Turing { step, length, level }) => Some(Playhead {
            x: step as f32 / length.max(1) as f32,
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
