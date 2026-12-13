//! A four-cell selector bar: the selected cell shows a label, the rest a mini.

use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_4X6},
    pixelcolor::BinaryColor,
    prelude::*,
    primitives::{Line, PrimitiveStyle, Rectangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};

use super::mini::{MiniState, draw_mini};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarCell {
    pub label: &'static str,
    pub mini: MiniState,
}

impl BarCell {
    pub const EMPTY: Self = Self {
        label: "",
        mini: MiniState::Empty,
    };
}

/// Draws four cells; `selected` is inverted and shows its label.
pub fn draw_bar<D>(
    display: &mut D,
    rect: Rectangle,
    cells: &[BarCell; 4],
    selected: usize,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = BinaryColor>,
{
    let width = rect.size.width / 4;
    let height = rect.size.height as i32;
    let stroke = PrimitiveStyle::with_stroke(BinaryColor::On, 1);
    let text_style = MonoTextStyle::new(&FONT_4X6, BinaryColor::On);
    let inverted_style = MonoTextStyle::new(&FONT_4X6, BinaryColor::Off);
    let centered = TextStyleBuilder::new()
        .alignment(Alignment::Center)
        .baseline(Baseline::Bottom)
        .build();

    for (index, cell) in cells.iter().enumerate() {
        let left = rect.top_left.x + (index as u32 * width) as i32;
        let cell_rect = Rectangle::new(
            Point::new(left, rect.top_left.y),
            Size::new(width, rect.size.height),
        );
        let center = Point::new(left + width as i32 / 2, rect.top_left.y + height - 1);

        if index == selected {
            cell_rect
                .into_styled(PrimitiveStyle::with_fill(BinaryColor::On))
                .draw(display)?;
            Text::with_text_style(cell.label, center, inverted_style, centered).draw(display)?;
        } else if !cell.label.is_empty() {
            Text::with_text_style(cell.label, center, text_style, centered).draw(display)?;
        } else {
            draw_mini(display, cell_rect, cell.mini)?;
        }
    }

    // Cell separators.
    for index in 1..4 {
        let x = rect.top_left.x + (index as u32 * width) as i32;
        Line::new(
            Point::new(x, rect.top_left.y),
            Point::new(x, rect.top_left.y + height - 1),
        )
        .into_styled(stroke)
        .draw(display)?;
    }
    Ok(())
}
