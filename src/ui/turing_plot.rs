//! Sampling the Turing buffer for the OLED plot.

use super::TuringParams;

/// The emitted CV, newest sample at the left edge.
///
/// The history stores the smoothed output, so ramps between steps are drawn
/// exactly as they were sent, not as idealised gates.
pub fn turing_plot_level(params: &TuringParams, x: u32) -> f32 {
    let len = params.history_len as usize;
    if len == 0 {
        return 0.5;
    }
    let index = ((x as usize * len) / 128).min(len - 1);
    params.history[index] as f32 / 127.0
}
