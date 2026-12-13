//! Platform-independent OLED frame drawing.

use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::{FONT_4X6, FONT_5X8}},
    pixelcolor::BinaryColor,
    prelude::*,
    primitives::{Line, PrimitiveStyle, Rectangle},
    text::Text,
};

use crate::core::LABELS;
use crate::ui::{
    BarCell, ContextGlyph, DisplaySnapshot, GlobalGlyph, MiniState, PolarityGlyph, ShapeUi, UiModel,
    VOICE_NAMES,
    draw_bar, draw_glyph_strip,
};

/// Glyph strip down the left edge: global state on top, context at the bottom.
const STRIP_W: i32 = 8;
/// Bars and body start after the strip.
const LEFT: i32 = STRIP_W;
const WIDTH: u32 = 128 - STRIP_W as u32;
const BAR_H: u32 = 10;
const VOICE_BAR_Y: i32 = 0;
const LANE_BAR_Y: i32 = 54;
/// Body area between the two bars.
const BODY_TOP: i32 = 10;
const BODY_BOT: i32 = 54;

/// Draws one complete frame for the given snapshot.
pub fn draw_snapshot<D>(display: &mut D, snapshot: &DisplaySnapshot) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let text_style = MonoTextStyle::new(&FONT_5X8, BinaryColor::On);

    draw_glyph_strip(
        display,
        Rectangle::new(Point::new(0, 0), Size::new(STRIP_W as u32, 64)),
        if snapshot.usb_connected {
            GlobalGlyph::Usb
        } else {
            GlobalGlyph::None
        },
        context_glyph(snapshot),
        polarity_glyph(snapshot),
        snapshot.sync,
    )?;

    draw_voice_bar(display, snapshot)?;
    draw_lane_bar(display, snapshot)?;
    draw_body(display, snapshot, text_style)
}

/// The name the selected voice cell shows instead of its voice name.
fn mode_label(snapshot: &DisplaySnapshot) -> &'static str {
    match &snapshot.model {
        Some(UiModel::ModTrigger(trigger)) => trigger.name,
        Some(UiModel::Quantizer(_)) => "Quant",
        Some(UiModel::Octave(_)) => "Octave",
        Some(UiModel::Glider(_)) => "Glide",
        None => "",
    }
}

fn polarity_glyph(snapshot: &DisplaySnapshot) -> PolarityGlyph {
    if !matches!(snapshot.model, Some(UiModel::ModTrigger(_))) {
        return PolarityGlyph::None;
    }
    if snapshot.bipolar {
        PolarityGlyph::Bipolar
    } else {
        PolarityGlyph::Unipolar
    }
}

fn context_glyph(snapshot: &DisplaySnapshot) -> ContextGlyph {
    let Some(UiModel::ModTrigger(trigger)) = &snapshot.model else {
        return ContextGlyph::None;
    };
    match trigger.trigger {
        crate::core::Trigger::NoteOnce { .. } => ContextGlyph::Once,
        crate::core::Trigger::NoteLoop { .. } => ContextGlyph::Loop,
        crate::core::Trigger::FreeLoop { .. } => ContextGlyph::Free,
    }
}

fn draw_voice_bar<D>(display: &mut D, snapshot: &DisplaySnapshot) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let mut cells = [BarCell::EMPTY; 4];
    for (index, cell) in cells.iter_mut().enumerate() {
        *cell = if index == snapshot.voice as usize {
            BarCell {
                label: mode_label(snapshot),
                mini: MiniState::Empty,
            }
        } else {
            BarCell {
                label: VOICE_NAMES.get(index).copied().unwrap_or(""),
                mini: MiniState::Empty,
            }
        };
    }
    draw_bar(
        display,
        Rectangle::new(Point::new(LEFT, VOICE_BAR_Y), Size::new(WIDTH, BAR_H)),
        &cells,
        snapshot.voice as usize,
    )
}

fn draw_lane_bar<D>(display: &mut D, snapshot: &DisplaySnapshot) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let base = snapshot.section.index() as usize * 4;
    let mut cells = [BarCell::EMPTY; 4];
    for (index, cell) in cells.iter_mut().enumerate() {
        *cell = if index == snapshot.lane as usize {
            BarCell {
                label: LABELS[base + index],
                mini: MiniState::Empty,
            }
        } else {
            BarCell {
                label: "",
                mini: snapshot.minis[index],
            }
        };
    }
    draw_bar(
        display,
        Rectangle::new(Point::new(LEFT, LANE_BAR_Y), Size::new(WIDTH, BAR_H)),
        &cells,
        snapshot.lane as usize,
    )
}

fn draw_body<D>(
    display: &mut D,
    snapshot: &DisplaySnapshot,
    text_style: MonoTextStyle<'_, BinaryColor>,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let Some(model) = &snapshot.model else {
        Text::new("Empty", Point::new(LEFT, BODY_TOP + 8), text_style).draw(display)?;
        return Ok(());
    };

    match model {
        UiModel::Octave(octave) => {
            use core::fmt::Write;
            let mut label = heapless::String::<24>::new();
            let _ = write!(label, "Octave: {} st", octave.shift);
            Text::new(&label, Point::new(LEFT, BODY_TOP + 8), text_style).draw(display)?;
        }
        UiModel::Glider(glider) => {
            use core::fmt::Write;
            let mut label = heapless::String::<24>::new();
            let _ = write!(label, "Glide: {} ms", glider.duration_ms);
            Text::new(&label, Point::new(LEFT, BODY_TOP + 8), text_style).draw(display)?;
        }
        UiModel::Quantizer(quantizer) => draw_quantizer(display, quantizer, text_style)?,
        UiModel::ModTrigger(trigger) => {
            draw_shape(display, snapshot, &trigger.shape)?;
            if let Some(rate) = trigger.rate {
                let small = MonoTextStyle::new(&FONT_4X6, BinaryColor::On);
                Text::new(rate, Point::new(LEFT, BODY_TOP + 6), small).draw(display)?;
            }
        }
    }
    Ok(())
}

/// Draws the quantizer root, names, and piano roll.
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

    let root_width = model.root.len() as i32 * 6;
    Text::new(model.root, Point::new(LEFT, BODY_TOP + 8), text_style).draw(display)?;
    Text::new(
        model.bank_short,
        Point::new(LEFT + root_width + 2, BODY_TOP + 8),
        text_style,
    )
    .draw(display)?;
    Text::new(
        model.scale_short.as_str(),
        Point::new(LEFT, BODY_TOP + 17),
        text_style,
    )
    .draw(display)?;
    if model.microtonal {
        Text::new("*", Point::new(121, BODY_TOP + 17), text_style).draw(display)?;
    }

    // Twelve keys across the body width.
    let key_width = WIDTH as i32 / 12;
    for key in 0..12u32 {
        let x = LEFT + key as i32 * key_width;
        let rect = Rectangle::new(
            Point::new(x, BODY_BOT - 13),
            Size::new(key_width as u32, 12),
        );
        rect.into_styled(line).draw(display)?;
        if model.notes & (1 << key) != 0 {
            Rectangle::new(
                Point::new(x + 1, BODY_BOT - 12),
                Size::new(key_width as u32 - 1, 10),
            )
            .into_styled(filled)
            .draw(display)?;
        }
        if key as u8 == model.root_pc {
            Rectangle::new(
                Point::new(x + key_width / 2 - 2, BODY_BOT - 16),
                Size::new(4, 2),
            )
            .into_styled(filled)
            .draw(display)?;
        }
    }
    Ok(())
}

/// Draws a modulation shape inside the body area.
fn draw_shape<D>(
    display: &mut D,
    snapshot: &DisplaySnapshot,
    shape: &ShapeUi,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let stroke = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let dotted = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let height = (BODY_BOT - BODY_TOP) as f32;
    let to_y = |level: f32| BODY_BOT - (level.clamp(0.0, 1.0) * height) as i32;

    if let ShapeUi::Turing(params) = shape {
        // Reserve the bottom of the body for the bit dots.
        let bot = BODY_BOT - 6;
        let turing_y = |level: f32| bot - (level.clamp(0.0, 1.0) * (bot - BODY_TOP) as f32) as i32;
        let bottom = params.bottom as u16;
        let range_top = (bottom + params.span as u16).min(127);
        draw_dotted_h(display, turing_y(bottom as f32 / 127.0), dotted)?;
        if range_top != bottom {
            draw_dotted_h(display, turing_y(range_top as f32 / 127.0), dotted)?;
        }
        draw_turing_stages(display, params, turing_y)?;
        return Ok(());
    }

    // Resample the 0..127 preview onto the body width so a full cycle ends
    // where it starts, and so the playhead lands on the drawn line.
    let sample = |x: u32| x * 127 / (WIDTH - 1);
    let level = |x: u32| shape.level_at(sample(x));
    let mut previous = to_y(level(0));
    for x in 1..WIDTH {
        let y = to_y(level(x));
        Line::new(
            Point::new(LEFT + x as i32 - 1, previous),
            Point::new(LEFT + x as i32, y),
        )
        .into_styled(stroke)
        .draw(display)?;
        previous = y;
    }

    if let ShapeUi::Lfo(_) = shape {
        draw_dotted_h(display, to_y(0.5), dotted)?;
    }

    if let Some(head) = snapshot.playhead {
        let x = LEFT + (head.x.clamp(0.0, 1.0) * (WIDTH - 1) as f32) as i32;
        let y = to_y(head.y.clamp(0.0, 1.0));
        Rectangle::new(Point::new(x - 1, (y - 1).max(BODY_TOP)), Size::new(3, 3))
            .into_styled(PrimitiveStyle::with_fill(BinaryColor::On))
            .draw(display)?;
    }
    Ok(())
}

/// Draws one bar and one bit dot per register stage.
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
    let width = WIDTH as i32 / stages;
    let center = width / 2;
    let dot_y = BODY_BOT - 3;
    let floor = crate::core::from_u8(params.bottom);

    for stage in 0..stages {
        let x = LEFT + stage * width + center;
        let level = params.stage_level(stage as u32);
        Line::new(Point::new(x, to_y(floor)), Point::new(x, to_y(level)))
            .into_styled(stroke)
            .draw(display)?;
        draw_bit_dot(display, x, dot_y, params.bit(stage as u32))?;
    }
    Ok(())
}

/// Draws one bit dot: a 5x5 rounded square, filled when the bit is set.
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

/// Draws a horizontally dotted line at `y` across the body.
fn draw_dotted_h<D>(
    display: &mut D,
    y: i32,
    style: PrimitiveStyle<BinaryColor>,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let mut x = LEFT;
    while x < LEFT + WIDTH as i32 {
        Line::new(Point::new(x, y), Point::new((x + 1).min(127), y))
            .into_styled(style)
            .draw(display)?;
        x += 4;
    }
    Ok(())
}
