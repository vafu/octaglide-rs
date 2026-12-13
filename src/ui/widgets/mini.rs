//! Miniature renderings of a lane's state, one cell wide.

use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_4X6},
    pixelcolor::BinaryColor,
    prelude::*,
    primitives::{Line, PrimitiveStyle, Rectangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};

use crate::core::EnvelopeMode;

/// The compact state the lane bar draws for an unselected lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniState {
    Empty,
    Text(&'static str),
    /// Wave shape only: depth and offset are deliberately not applied.
    Lfo {
        shape: u8,
    },
    /// One dot per loop stage, filled when the bit is set.
    Turing {
        register: u32,
        length: u8,
    },
    /// A miniature ADSR.
    Envelope {
        mode: EnvelopeMode,
        attack: u8,
        decay: u8,
        sustain: u8,
        release: u8,
    },
}

/// Draws `state` inside `rect`.
pub fn draw_mini<D>(display: &mut D, rect: Rectangle, state: MiniState) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let stroke = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let fill = PrimitiveStyle::with_fill(BinaryColor::On);
    // Keep a margin around every preview so it never touches the cell edges.
    let pad_x = 2;
    let pad_y = 1;
    let left = rect.top_left.x + pad_x;
    let top = rect.top_left.y + pad_y;
    let width = rect.size.width as i32 - 2 * pad_x;
    let height = rect.size.height as i32 - 2 * pad_y;
    let center_y = top + height / 2;

    match state {
        MiniState::Empty => {}
        MiniState::Text(label) => {
            let text_style = MonoTextStyle::new(&FONT_4X6, BinaryColor::On);
            Text::with_text_style(
                label,
                Point::new(left + width / 2, top + height - 1),
                text_style,
                TextStyleBuilder::new()
                    .alignment(Alignment::Center)
                    .baseline(Baseline::Bottom)
                    .build(),
            )
            .draw(display)?;
        }
        MiniState::Lfo { shape } => {
            // Use the full padded height so the shape reads at a glance.
            let span = (height - 1) as f32;
            let position = shape as f32 / 127.0 * 3.0;
            let to_y = |x: i32| {
                let phase = x as f32 / (width - 1).max(1) as f32;
                let wave = crate::core::consumers::lfo::morph_wave(position, phase);
                center_y - (wave * span / 2.0) as i32
            };
            let mut previous = to_y(0);
            for x in 1..width {
                let y = to_y(x);
                Line::new(Point::new(left + x - 1, previous), Point::new(left + x, y))
                    .into_styled(stroke)
                    .draw(display)?;
                previous = y;
            }
        }
        MiniState::Turing { register, length } => {
            let stages = length.max(1) as i32;
            let step = width / stages;
            for stage in 0..stages {
                let x = left + stage * step + step / 2;
                let set = stage < 16 && (register >> stage) & 1 != 0;
                let y = center_y;
                if set {
                    Rectangle::new(Point::new(x - 1, y - 1), Size::new(2, 2))
                        .into_styled(fill)
                        .draw(display)?;
                } else {
                    Rectangle::new(Point::new(x - 1, y - 1), Size::new(2, 2))
                        .into_styled(stroke)
                        .draw(display)?;
                }
            }
        }
        MiniState::Envelope {
            mode,
            attack,
            decay,
            sustain,
            release,
        } => {
            let params = crate::core::EnvelopeParams {
                attack: crate::core::EnvelopeStageParams {
                    duration: attack,
                    curve: 64,
                },
                decay: crate::core::EnvelopeStageParams {
                    duration: decay,
                    curve: 64,
                },
                release: crate::core::EnvelopeStageParams {
                    duration: release,
                    curve: 64,
                },
                sustain,
                mode,
                trigger: crate::core::Trigger::NOTE_ONCE,
            };
            let span = (height - 1) as f32;
            let to_y = |x: i32| {
                let sample = x as u32 * 127 / (width - 1).max(1) as u32;
                let level = crate::ui::envelope_plot_level(&params, sample);
                top + (span * (1.0 - level)) as i32
            };
            let mut previous = to_y(0);
            for x in 1..width {
                let y = to_y(x);
                Line::new(Point::new(left + x - 1, previous), Point::new(left + x, y))
                    .into_styled(stroke)
                    .draw(display)?;
                previous = y;
            }
        }
    }
    Ok(())
}
