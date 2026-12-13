//! Rolling scope window, one row per plot.

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};
use std::time::Instant;

use ringbuf::{HeapCons, traits::Consumer};

use eframe::egui::{self, Color32, Stroke};

use crate::{
    acq::{DISPLAY_CAPACITY, Sample, WINDOW_SECS},
    cli::{Options, Plot},
    trace::Trace,
};

/// Repaint interval.
const FRAME_MS: u64 = 33;

/// Half-width of the duplicate marker, in pixels.
const MARKER_HALF: f32 = 4.0;

/// Stroke width for duplicate markers; thicker than the trace so they read.
const MARKER_STROKE: f32 = 1.6;

/// Radius of the green dot marking a real MIDI event.
const REAL_DOT_RADIUS: f32 = 1.2;

/// One plot's input stream and rolling trace.
pub struct PlotState {
    pub plot: Plot,
    /// Ring B: uniform samples produced by the acquisition stage.
    samples: HeapCons<Sample>,
    /// What the plot draws: a fixed-rate ring of values.
    trace: Trace,
    /// Counts matched updates; consumed to show updates/s.
    rate_count: Arc<AtomicU32>,
    rate_hz: f32,
    rate_at: Instant,
}

impl PlotState {
    pub fn new(plot: Plot, samples: HeapCons<Sample>, rate_count: Arc<AtomicU32>) -> Self {
        Self {
            plot,
            samples,
            trace: Trace::with_capacity(DISPLAY_CAPACITY),
            rate_count,
            rate_hz: 0.0,
            rate_at: Instant::now(),
        }
    }

    fn update_rate(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.rate_at);
        if elapsed >= std::time::Duration::from_millis(500) {
            let count = self.rate_count.swap(0, Ordering::Relaxed);
            self.rate_hz = crate::acq::rate_hz(count, elapsed);
            self.rate_at = now;
        }
    }
}

pub struct ScopeApp {
    options: Options,
    plots: Vec<PlotState>,
    port_name: String,
    error: Option<String>,
    frozen: bool,
}

impl ScopeApp {
    pub fn new(options: Options, plots: Vec<PlotState>, port_name: String) -> Self {
        Self {
            options,
            plots,
            port_name,
            error: None,
            frozen: false,
        }
    }

    pub fn with_error(mut self, error: String) -> Self {
        self.error = Some(error);
        self
    }
}

impl eframe::App for ScopeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(FRAME_MS));

        if ui.input(|input| input.key_pressed(egui::Key::Space)) {
            self.frozen = !self.frozen;
        }

        // Drain each plot's ring into its display trace unless frozen.
        if !self.frozen {
            for state in &mut self.plots {
                while let Some(value) = state.samples.try_pop() {
                    state.trace.push(value);
                }
                state.update_rate();
            }
        }

        // The header carries the live value so the 14-bit resolution is
        // visible: a 7-bit source never reads above 127 here.
        let title = describe(&self.options, &self.port_name);
        let readouts: Vec<String> = self
            .plots
            .iter_mut()
            .map(|state| {
                let value = state.trace.latest().unwrap_or(0.0);
                format!(
                    "CC {} ch {} = {:.0}/16383  {:.0} Hz",
                    state.plot.cc,
                    state.plot.channel + 1,
                    value,
                    state.rate_hz
                )
            })
            .collect();

        egui::Panel::top("header")
            .exact_size(18.0)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.small(title);
                    for readout in &readouts {
                        ui.small(readout);
                    }
                    ui.small(format!("{WINDOW_SECS:.0}s"));
                    ui.small(if self.frozen { "FROZEN" } else { "Space" });
                    if let Some(error) = &self.error {
                        ui.small(egui::RichText::new(error).color(Color32::RED));
                    }
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            // Stack one plot row per configured lane.
            let rows = self.plots.len().max(1);
            let row_height = ui.available_height() / rows as f32;
            for state in &mut self.plots {
                let (response, painter) =
                    ui.allocate_painter(egui::vec2(ui.available_width(), row_height), egui::Sense::hover());
                draw_plot(&painter, response.rect, &mut state.trace, state.plot);
                ui.add_space(2.0);
            }
        });
    }
}

/// Window title for the configured plots.
pub fn describe(options: &Options, port_name: &str) -> String {
    let labels: Vec<String> = options
        .plots
        .iter()
        .map(|plot| format!("CC {} ch {}", plot.cc, plot.channel + 1))
        .collect();
    format!("{}  [{}]", labels.join("  "), port_name)
}

fn draw_plot(painter: &egui::Painter, rect: egui::Rect, trace: &mut Trace, plot: Plot) {
    painter.rect_filled(rect, 0.0, Color32::from_rgb(8, 8, 10));

    let stroke = Stroke::new(
        1.5,
        Color32::from_rgb(plot.color.r, plot.color.g, plot.color.b),
    );

    // Horizontal guides at 0, mid and full of the 14-bit range.
    let grid = Stroke::new(1.0, Color32::from_rgb(30, 30, 36));
    for value in [0.0f32, 8191.5, 16383.0] {
        let y = value_to_y(rect, value);
        painter.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            grid,
        );
    }

    // Position in the buffer is time: the newest sample sits at the right edge.
    let capacity = trace.capacity() as f32;
    let (first, second) = trace.slices();
    let total = first.len() + second.len();
    if total < 2 {
        return;
    }

    let mut points = Vec::with_capacity(total);
    let mut duplicates = Vec::new();
    let mut real = Vec::new();
    for (index, point) in first.iter().chain(second).enumerate() {
        let at = sample_position(rect, index, capacity, point.value);
        points.push(at);
        if point.is_duplicate {
            duplicates.push(at);
        }
        if point.is_real {
            real.push(at);
        }
    }
    painter.add(egui::Shape::line(points, stroke));

    // A real MIDI event is marked with a small green dot, so held
    // (interpolated) samples between events are visually distinct.
    let dot = Color32::from_rgb(80, 220, 120);
    for at in real {
        painter.circle_filled(at, REAL_DOT_RADIUS, dot);
    }

    // A duplicate is drawn as an X: the source re-sent the value it already had.
    let marker_stroke = Stroke::new(MARKER_STROKE, Color32::from_rgb(255, 90, 90));
    for at in duplicates {
        draw_marker(painter, at, MARKER_HALF, marker_stroke);
    }
}

/// Where sample `index` of `capacity` is drawn.
fn sample_position(rect: egui::Rect, index: usize, capacity: f32, value: f32) -> egui::Pos2 {
    let x = (index as f32 + 1.0) / capacity;
    egui::pos2(rect.left() + x * rect.width(), value_to_y(rect, value))
}

/// Draws an X centred on `at`.
fn draw_marker(painter: &egui::Painter, at: egui::Pos2, half: f32, stroke: Stroke) {
    painter.line_segment(
        [
            egui::pos2(at.x - half, at.y - half),
            egui::pos2(at.x + half, at.y + half),
        ],
        stroke,
    );
    painter.line_segment(
        [
            egui::pos2(at.x - half, at.y + half),
            egui::pos2(at.x + half, at.y - half),
        ],
        stroke,
    );
}

fn value_to_y(rect: egui::Rect, value: f32) -> f32 {
    let normalized = (value / 16383.0).clamp(0.0, 1.0);
    rect.bottom() - normalized * rect.height()
}
