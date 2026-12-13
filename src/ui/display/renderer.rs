//! Platform-independent OLED frame drawing.

use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_5X8},
    pixelcolor::BinaryColor,
    prelude::*,
    primitives::{Line, PrimitiveStyle, Rectangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};

use super::status::draw_usb_status;
use crate::ui::{DisplaySnapshot, ShapeUi, UiModel};

/// Draws one complete frame for the given snapshot.
pub fn draw_snapshot<D>(display: &mut D, snapshot: &DisplaySnapshot) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let line_style = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let text_style = MonoTextStyle::new(&FONT_5X8, BinaryColor::On);
    let usb_connected = snapshot.usb_connected;

    let Some(current) = snapshot.model else {
        draw_usb_status(display, usb_connected)?;
        draw_heading(display, snapshot, text_style)?;
        Text::new("Empty", Point::new(0, 22), text_style).draw(display)?;
        return Ok(());
    };

    if let UiModel::Octave(model) = current {
        use core::fmt::Write;
        let mut label = heapless::String::<32>::new();
        let _ = write!(label, "Octave: {} st", model.shift);
        draw_readout(display, snapshot, text_style, &[&label])?;
        return Ok(());
    }

    if let UiModel::Glider(model) = current {
        use core::fmt::Write;
        let mut label = heapless::String::<32>::new();
        let _ = write!(label, "Glide: {} ms", model.duration_ms);
        draw_readout(display, snapshot, text_style, &[&label])?;
        return Ok(());
    }

    if let UiModel::Quantizer(model) = current {
        draw_usb_status(display, usb_connected)?;
        draw_heading(display, snapshot, text_style)?;
        draw_quantizer(display, &model, text_style)?;
        return Ok(());
    }

    let UiModel::ModTrigger(current) = current else {
        return Ok(());
    };

    draw_usb_status(display, usb_connected)?;

    let turing = match &current.shape {
        ShapeUi::Turing(params) => Some(params),
        _ => None,
    };
    if let Some(params) = turing {
        use core::fmt::Write;
        let mut status = heapless::String::<24>::new();
        // Show the resulting flip probability, not the knob position: at low
        // lock the machine is nearly Mobius, which is what the panel does.
        match params.lock {
            127 => {
                let _ = write!(status, "LOCKED   LEN {}", params.length);
            }
            0 => {
                let _ = write!(status, "MOBIUS   LEN {}", params.length);
            }
            _ => {
                let _ = write!(
                    status,
                    "FLIP {}%  LEN {}",
                    params.flip_percent(),
                    params.length
                );
            }
        }
        Text::new(&status, Point::new(0, 17), text_style).draw(display)?;
    }

    let mode_str = current.name;
    draw_heading(display, snapshot, text_style)?;
    Text::with_text_style(
        mode_str,
        Point::new(64, 63),
        text_style,
        TextStyleBuilder::new()
            .alignment(Alignment::Center)
            .baseline(Baseline::Bottom)
            .build(),
    )
    .draw(display)?;

    // Trigger policy, bottom-left: ONCE / LOOP / FREE.
    let trig_str = match current.trigger {
        crate::core::Trigger::NoteOnce { .. } => "ONCE",
        crate::core::Trigger::NoteLoop { .. } => "LOOP",
        crate::core::Trigger::FreeLoop { .. } => "FREE",
    };
    Text::with_text_style(
        trig_str,
        Point::new(0, 63),
        text_style,
        TextStyleBuilder::new()
            .alignment(Alignment::Left)
            .baseline(Baseline::Bottom)
            .build(),
    )
    .draw(display)?;

    // The Turing needs a spare row under the plot for its bit dots.
    let top = if turing.is_some() { 21 } else { 9 };
    let bot = if turing.is_some() { 45 } else { 54 };
    let height = bot - top;
    // Lane meters share the free header space beside the USB indicator.
    const LANE_METER_BASELINE: i32 = 8;

    let to_y = |lv: f32| bot - (lv.clamp(0.0, 1.0) * height as f32) as i32;

    // A Turing machine is drawn as its register: one stage per segment, a
    // vertical bar for the stage's level and a dot below for its bit. Static,
    // so it only redraws when the register changes.
    if let ShapeUi::Turing(params) = &current.shape {
        let dotted = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
        let bottom = params.bottom as u16;
        let range_top = (bottom + params.span as u16).min(127);
        draw_dotted_h(display, to_y(bottom as f32 / 127.0), dotted)?;
        if range_top != bottom {
            draw_dotted_h(display, to_y(range_top as f32 / 127.0), dotted)?;
        }
        draw_turing_stages(display, params, to_y)?;
        draw_lane_levels(display, &snapshot.lanes, LANE_METER_BASELINE)?;
        return Ok(());
    }

    let level = |x: u32| current.shape.level_at(x);
    let mut prev_y = to_y(level(0));
    for x in 1u32..128 {
        let y = to_y(level(x));
        Line::new(Point::new(x as i32 - 1, prev_y), Point::new(x as i32, y))
            .into_styled(line_style)
            .draw(display)?;
        prev_y = y;
    }

    // For an LFO, mark the fixed bipolar zero line at the scope's vertical
    // center, so a shifted (offset) wave reads against a stable reference.
    if let ShapeUi::Lfo(_) = &current.shape {
        let dotted = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
        draw_dotted_h(display, to_y(0.5), dotted)?;
    }

    // Live playhead: a dot riding on the shape at the current phase/progress.
    if let Some(head) = snapshot.playhead {
        let x = (head.x.clamp(0.0, 1.0) * 127.0) as i32;
        let y = to_y(head.y.clamp(0.0, 1.0));
        Rectangle::new(
            Point::new((x - 1).max(0), (y - 1).max(top)),
            Size::new(3, 3),
        )
        .into_styled(PrimitiveStyle::with_fill(BinaryColor::On))
        .draw(display)?;
    }

    draw_lane_levels(display, &snapshot.lanes, LANE_METER_BASELINE)?;

    Ok(())
}

/// Draws one bit dot: a 5x5 rounded square, filled when the bit is set.
///
/// The corners are clipped so the hollow dot reads as a ring rather than a
/// box, without the doubled corner pixels a small circle produces. The shape
/// is square, so it stays symmetric at every loop length.
fn draw_bit_dot<D>(display: &mut D, cx: i32, cy: i32, set: bool) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let stroke = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let mut line = |x0: i32, y0: i32, x1: i32, y1: i32| {
        Line::new(Point::new(x0, y0), Point::new(x1, y1))
            .into_styled(stroke)
            .draw(display)
    };
    // Top and bottom edges are inset by one pixel; the sides span the middle.
    line(cx - 1, cy - 2, cx + 1, cy - 2)?;
    line(cx - 1, cy + 2, cx + 1, cy + 2)?;
    if set {
        line(cx - 2, cy - 1, cx + 2, cy - 1)?;
        line(cx - 2, cy, cx + 2, cy)?;
        line(cx - 2, cy + 1, cx + 2, cy + 1)?;
    } else {
        line(cx - 2, cy - 1, cx - 2, cy + 1)?;
        line(cx + 2, cy - 1, cx + 2, cy + 1)?;
    }
    Ok(())
}

/// Draws one vertical bar and one bit dot per register stage.
fn draw_turing_stages<D>(
    display: &mut D,
    params: &crate::ui::TuringParams,
    to_y: impl Fn(f32) -> i32,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let stroke = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let stages = params.length.max(1) as i32;
    let width = 128 / stages;
    let center = width / 2;
    // The dots sit below the plot, above the bottom label row.
    let dot_y = 50;
    // Bars start at the window's floor, not the panel's, so an offset shifts
    // the whole staircase up with it.
    let floor = crate::core::from_u8(params.bottom);

    for stage in 0..stages {
        let x = stage * width + center;
        let level = params.stage_level(stage as u32);
        Line::new(Point::new(x, to_y(floor)), Point::new(x, to_y(level)))
            .into_styled(stroke)
            .draw(display)?;

        draw_bit_dot(display, x, dot_y, params.bit(stage as u32))?;
    }
    Ok(())
}

/// Draws the standard status/heading plus a few text lines.
fn draw_readout<D>(
    display: &mut D,
    snapshot: &DisplaySnapshot,
    text_style: MonoTextStyle<'_, BinaryColor>,
    lines: &[&str],
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    draw_usb_status(display, snapshot.usb_connected)?;
    draw_heading(display, snapshot, text_style)?;
    for (index, line) in lines.iter().enumerate() {
        Text::new(line, Point::new(0, 20 + index as i32 * 12), text_style).draw(display)?;
    }
    Ok(())
}

/// Draws the quantizer root box, bank/scale names and piano roll.
fn draw_quantizer<D>(
    display: &mut D,
    model: &crate::ui::QuantizerUi,
    text_style: MonoTextStyle<'_, BinaryColor>,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let line = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let filled = PrimitiveStyle::with_fill(BinaryColor::On);

    // The root is underlined rather than boxed: a box around a single glyph
    // reads as an empty frame, while an underline keeps "C Maj" on one line.
    // Text y is the font baseline. The root is identified by the marker on
    // the piano roll, so no underline is needed here.
    let root_width = model.root.len() as i32 * 6;
    Text::new(model.root, Point::new(0, 20), text_style).draw(display)?;
    Text::new(model.bank_short, Point::new(root_width + 2, 20), text_style).draw(display)?;
    Text::new(model.scale_short.as_str(), Point::new(0, 32), text_style).draw(display)?;
    if model.microtonal {
        Text::new("*", Point::new(121, 32), text_style).draw(display)?;
    }

    for key in 0..12u32 {
        let x = 4 + key as i32 * 10;
        Rectangle::new(Point::new(x, 38), Size::new(10, 14))
            .into_styled(line)
            .draw(display)?;
        if model.notes & (1 << key) != 0 {
            Rectangle::new(Point::new(x + 1, 39), Size::new(8, 12))
                .into_styled(filled)
                .draw(display)?;
        }
        if key as u8 == model.root_pc {
            Rectangle::new(Point::new(x + 3, 35), Size::new(4, 2))
                .into_styled(filled)
                .draw(display)?;
        }
    }
    Ok(())
}

/// Draws one small bar per modulation lane in the top-left header.
fn draw_lane_levels<D>(display: &mut D, lanes: &[Option<f32>], bottom: i32) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let style = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    for (index, level) in lanes.iter().enumerate() {
        let Some(level) = level else {
            continue;
        };
        let height = (level.clamp(0.0, 1.0) * 8.0) as i32;
        if height == 0 {
            continue;
        }
        let x = 8 + index as i32 * 6;
        Line::new(Point::new(x, bottom), Point::new(x, bottom - height))
            .into_styled(style)
            .draw(display)?;
    }
    Ok(())
}

/// Draws a horizontally dotted line at `y` across the plot area.
fn draw_dotted_h<D>(
    display: &mut D,
    y: i32,
    style: PrimitiveStyle<BinaryColor>,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let mut x = 0i32;
    while x < 128 {
        Line::new(Point::new(x, y), Point::new((x + 1).min(127), y))
            .into_styled(style)
            .draw(display)?;
        x += 4;
    }
    Ok(())
}

fn draw_heading<D>(
    display: &mut D,
    snapshot: &DisplaySnapshot,
    text_style: MonoTextStyle<'_, BinaryColor>,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    use core::fmt::Write;
    let mut heading = heapless::String::<32>::new();
    let _ = write!(
        heading,
        "T{} V{} {}{}",
        snapshot.track + 1,
        snapshot.voice + 1,
        snapshot.section.label(),
        snapshot.lane + 1,
    );
    Text::with_alignment(&heading, Point::new(127, 7), text_style, Alignment::Right)
        .draw(display)?;
    Ok(())
}
