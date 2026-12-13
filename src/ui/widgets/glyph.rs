//! The always-visible glyph strip: global state on top, context at the bottom.

use embedded_graphics::{
    pixelcolor::BinaryColor,
    prelude::*,
    primitives::{Line, PrimitiveStyle, Rectangle},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalGlyph {
    None,
    Usb,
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

    let top = rect.top_left.y + 2;
    match global {
        GlobalGlyph::None => {}
        GlobalGlyph::Usb => {
            // A 3x3 "U": two uprights joined at the base.
            Line::new(Point::new(x, top), Point::new(x, top + 1))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x + 2, top), Point::new(x + 2, top + 1))
                .into_styled(stroke)
                .draw(display)?;
            Line::new(Point::new(x, top + 2), Point::new(x + 2, top + 2))
                .into_styled(stroke)
                .draw(display)?;
        }
    }

    let bottom = rect.top_left.y + height - 6;
    match context {
        ContextGlyph::None => {}
        ContextGlyph::Once => {
            // A 3x3 play triangle.
            let points = [
                Point::new(x, bottom),
                Point::new(x, bottom + 2),
                Point::new(x + 2, bottom + 1),
                Point::new(x, bottom),
            ];
            for pair in points.windows(2) {
                Line::new(pair[0], pair[1])
                    .into_styled(stroke)
                    .draw(display)?;
            }
        }
        ContextGlyph::Loop => {
            // A 3x3 loop: a square with a missing corner.
            let points = [
                Point::new(x, bottom + 2),
                Point::new(x, bottom),
                Point::new(x + 2, bottom),
                Point::new(x + 2, bottom + 1),
            ];
            for pair in points.windows(2) {
                Line::new(pair[0], pair[1])
                    .into_styled(stroke)
                    .draw(display)?;
            }
        }
        ContextGlyph::Free => {
            // A 3x2 zigzag, standing in for a free-running wave.
            let points = [
                Point::new(x, bottom + 2),
                Point::new(x + 1, bottom),
                Point::new(x + 2, bottom + 2),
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
