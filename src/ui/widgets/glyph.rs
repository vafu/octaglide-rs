//! The always-visible glyph strip: global state on top, context at the bottom.

use embedded_graphics::{
    pixelcolor::BinaryColor,
    prelude::*,
    primitives::{Circle, Line, PrimitiveStyle, Rectangle},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalGlyph {
    None,
    Usb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolarityGlyph {
    None,
    Unipolar,
    Bipolar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextGlyph {
    None,
    Once,
    Loop,
    Free,
}

/// Draws the strip: global glyph at the top, context glyph at the bottom.
pub fn draw_glyph_strip<D>(
    display: &mut D,
    rect: Rectangle,
    global: GlobalGlyph,
    context: ContextGlyph,
    polarity: PolarityGlyph,
    sync: bool,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let stroke = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let x = rect.top_left.x + 1;
    let height = rect.size.height as i32;

    // A hairline keeps the strip visually separate from the bars.
    Line::new(
        Point::new(
            rect.top_left.x + rect.size.width as i32 - 1,
            rect.top_left.y,
        ),
        Point::new(
            rect.top_left.x + rect.size.width as i32 - 1,
            rect.top_left.y + height - 1,
        ),
    )
    .into_styled(stroke)
    .draw(display)?;

    // Sync clock, above the context glyph.
    if sync {
        let clock_y = rect.top_left.y + height - 16;
        let clock_x = rect.top_left.x + 1;
        Circle::new(Point::new(clock_x, clock_y), 5)
            .into_styled(stroke)
            .draw(display)?;
        Line::new(
            Point::new(clock_x + 2, clock_y + 2),
            Point::new(clock_x + 2, clock_y + 1),
        )
        .into_styled(stroke)
        .draw(display)?;
        Line::new(
            Point::new(clock_x + 2, clock_y + 2),
            Point::new(clock_x + 3, clock_y + 3),
        )
        .into_styled(stroke)
        .draw(display)?;
    }

    let top = rect.top_left.y + 22;
    match global {
        GlobalGlyph::None => {}
        GlobalGlyph::Usb => {
            // A "U": two uprights joined at the base.
            Line::new(Point::new(x, top), Point::new(x, top + 3))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x + 4, top), Point::new(x + 4, top + 3))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x, top + 3), Point::new(x + 4, top + 3))
                .into_styled(stroke)
                .draw(display)?;
        }
    }

    // CV polarity: an up arrow for unipolar, a plus-minus for bipolar.
    match polarity {
        PolarityGlyph::None => {}
        PolarityGlyph::Unipolar => {
            let y = rect.top_left.y + 37;
            Line::new(Point::new(x + 2, y), Point::new(x + 2, y - 5))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x + 2, y - 5), Point::new(x, y - 3))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x + 2, y - 5), Point::new(x + 4, y - 3))
                .into_styled(stroke)
                .draw(display)?;
        }
        PolarityGlyph::Bipolar => {
            // A double-headed arrow: the lane spans -5 V to +5 V.
            let y = rect.top_left.y + 34;
            Line::new(Point::new(x + 2, y - 5), Point::new(x + 2, y + 5))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x + 2, y - 5), Point::new(x, y - 3))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x + 2, y - 5), Point::new(x + 4, y - 3))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x + 2, y + 5), Point::new(x, y + 3))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x + 2, y + 5), Point::new(x + 4, y + 3))
                .into_styled(stroke)
                .draw(display)?;
        }
    }

    let bottom = rect.top_left.y + height - 7;
    match context {
        ContextGlyph::None => {}
        ContextGlyph::Once => {
            // A play-once triangle.
            Line::new(Point::new(x, bottom), Point::new(x, bottom + 4))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x, bottom + 4), Point::new(x + 4, bottom + 2))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x + 4, bottom + 2), Point::new(x, bottom))
                .into_styled(stroke)
                .draw(display)?;
        }
        ContextGlyph::Loop => {
            Circle::new(Point::new(x, bottom), 5)
                .into_styled(stroke)
                .draw(display)?;
        }
        ContextGlyph::Free => {
            // A small zigzag, standing in for a free-running wave.
            let points = [
                Point::new(x, bottom + 3),
                Point::new(x + 1, bottom + 1),
                Point::new(x + 2, bottom + 3),
                Point::new(x + 3, bottom + 1),
                Point::new(x + 4, bottom + 3),
            ];
            for pair in points.windows(2) {
                Line::new(pair[0], pair[1])
                    .into_styled(stroke)
                    .draw(display)?;
            }
        }
    }
    Ok(())
}
