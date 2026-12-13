use crate::core::{FixedName, MAX_NAME};

mod buttons;
mod controller;
mod display;
mod encoder;
mod envelope_plot;
mod section;
mod selection;
mod snapshot;
mod widgets;

pub use buttons::{ButtonDebouncer, take_next_release};
pub use controller::{Controller, UiEvent};
pub use display::draw_snapshot;
pub use encoder::EncoderDecoder;
pub(crate) use envelope_plot::{envelope_plot_level, lfo_plot_level};
pub use section::Section;
pub use selection::Selection;
pub use widgets::{
    BarCell, ContextGlyph, GlobalGlyph, MiniState, PolarityGlyph, draw_bar, draw_glyph_strip,
};

#[cfg(test)]
mod test;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonEdge {
    pub index: u8,
    pub pressed: bool,
    pub at_ms: u32,
}

pub const ENCODER_BUTTON_INDEX: u8 = 4;
/// Shift button: the repurposed reset switch on P7.
pub const SHIFT_BUTTON_INDEX: u8 = 5;
pub const BUTTON_QUEUE_CAPACITY: usize = 16;
pub type ButtonSender = rtic_sync::channel::Sender<'static, ButtonEdge, BUTTON_QUEUE_CAPACITY>;
pub type ButtonReceiver = rtic_sync::channel::Receiver<'static, ButtonEdge, BUTTON_QUEUE_CAPACITY>;

pub type UiWriter = rtic_sync::signal::SignalWriter<'static, DisplaySnapshot>;
pub type UiReader = rtic_sync::signal::SignalReader<'static, DisplaySnapshot>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModTriggerUi {
    pub name: &'static str,
    /// The same settings the engine plays, so the plot cannot drift.
    pub shape: ShapeUi,
    /// Trigger policy for the lane (independent of the shape).
    pub trigger: crate::core::Trigger,
    /// Musical division when clock sync is on.
    pub rate: Option<&'static str>,
}

/// The modulation shape the display plots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShapeUi {
    Envelope(crate::core::EnvelopeParams),
    Lfo(crate::core::LfoParams),
    Turing(TuringParams),
    Passthrough,
}

impl ShapeUi {
    /// Samples this shape's plot at horizontal pixel `x`.
    pub fn level_at(&self, x: u32) -> f32 {
        match self {
            Self::Envelope(envelope) => envelope_plot_level(envelope, x),
            Self::Lfo(lfo) => lfo_plot_level(lfo, x),
            // The Turing is drawn as discrete stages, never sampled.
            Self::Turing(_) => 0.5,
            Self::Passthrough => 0.5,
        }
    }
}

/// The Turing buffer and window the display plots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TuringParams {
    pub register: u32,
    pub length: u8,
    pub bottom: u8,
    pub span: u8,
    pub lock: u8,
}

impl TuringParams {
    /// Probability that a feedback bit flips, in whole percent.
    ///
    /// Rounded, so the knob's midpoint reads 50% rather than 49 or 51.
    pub fn flip_percent(&self) -> u32 {
        let flip = 127 - self.lock as u32;
        (flip * 200 + 127) / (2 * 127)
    }

    /// The register bit for one loop stage.
    pub fn bit(&self, stage: u32) -> bool {
        stage < self.length as u32 && (self.register >> stage) & 1 != 0
    }

    /// The CV the loop emits at that step, mapped through the window.
    ///
    /// The register shifts left each clock, so step `k` reads the register
    /// rotated by `k`. This is the value the loop will actually play.
    pub fn stage_level(&self, stage: u32) -> f32 {
        let length = self.length.max(1) as u32;
        let mask = (1u32 << length) - 1;
        let k = stage % length;
        let rotated = if k == 0 {
            self.register
        } else {
            ((self.register << k) | (self.register >> (length - k))) & mask
        };
        let window = crate::core::LevelWindow {
            bottom: self.bottom,
            span: self.span,
        };
        window.apply(crate::core::dac_level(rotated, self.length))
    }
}

/// The consumer model the display renders.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiModel {
    Octave(OctaveUi),
    Glider(GliderUi),
    ModTrigger(ModTriggerUi),
    Quantizer(QuantizerUi),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuantizerUi {
    pub root: &'static str,
    pub bank_short: &'static str,
    pub scale_short: FixedName<MAX_NAME>,
    pub notes: u16,
    pub root_pc: u8,
    pub microtonal: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OctaveUi {
    pub shift: i8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GliderUi {
    pub enabled: bool,
    pub duration_ms: u32,
    pub bend_range_semitones: f32,
    pub note_on_velocity: u8,
}

/// Position of the live playhead on the current shape's plot.
///
/// Both axes are normalized: `x` runs across the panel, `y` from the bottom
/// rail to the top rail. The renderer scales them to pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playhead {
    pub x: f32,
    pub y: f32,
}

/// Voice names shown in the top bar.
pub const VOICE_NAMES: [&str; crate::core::MAX_VOICES] = ["Chord", "Bass", "A", "B"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplaySnapshot {
    pub voice: u8,
    pub section: Section,
    pub lane: u8,
    pub usb_connected: bool,
    pub model: Option<UiModel>,
    /// Live phase/progress of the selected consumer, if it is moving.
    pub playhead: Option<Playhead>,
    /// Current output level of each modulation lane on this voice.
    pub lanes: [Option<f32>; crate::core::LANE_COUNT],
    /// Compact state of each lane in the selected section, for the lane bar.
    pub minis: [MiniState; 4],
    /// Sliders waiting for pickup, one bit per slider.
    pub pickup: u8,
    /// Whether the selected consumer has clock sync enabled.
    pub sync: bool,
    /// Whether the selected lane outputs bipolar CV (and therefore hi-res).
    pub bipolar: bool,
}
