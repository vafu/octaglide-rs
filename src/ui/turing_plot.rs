//! Sampling the Turing buffer for the OLED plot.

use super::TuringParams;

/// The loop's bit at `x`, mapped through the bottom/span window.
///
/// `x` runs across the panel, so the whole loop is visible regardless of its
/// length. The buffer is drawn as a staircase, matching the LED bar.
pub fn turing_plot_level(params: &TuringParams, x: u32) -> f32 {
    let length = params.length.max(1) as u32;
    let index = (x * length / 128) % length;
    let bit = (params.register >> index) & 1;
    let level = bit as f32;
    let bottom = params.bottom as f32 / 127.0;
    let span = params.span as f32 / 127.0;
    (bottom + span * level).clamp(0.0, 1.0)
}
