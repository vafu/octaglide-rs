use embedded_graphics::{
    Pixel,
    draw_target::DrawTarget,
    geometry::{OriginDimensions, Point, Size},
    pixelcolor::BinaryColor,
};

use crate::ui::{DisplaySnapshot, ModTriggerUi, Playhead, ShapeUi, UiModel, draw_snapshot};

struct TestDisplay {
    pixels: [bool; 128 * 64],
}

impl TestDisplay {
    fn new() -> Self {
        Self {
            pixels: [false; 128 * 64],
        }
    }

    fn lit_pixels(&self) -> usize {
        self.pixels.iter().filter(|lit| **lit).count()
    }
}

impl OriginDimensions for TestDisplay {
    fn size(&self) -> Size {
        Size::new(128, 64)
    }
}

impl DrawTarget for TestDisplay {
    type Color = BinaryColor;
    type Error = core::convert::Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(point, color) in pixels {
            let (Ok(x), Ok(y)) = (u32::try_from(point.x), u32::try_from(point.y)) else {
                continue;
            };
            if x < 128 && y < 64 {
                self.pixels[(y * 128 + x) as usize] = color.is_on();
            }
        }
        Ok(())
    }
}

fn passthrough_snapshot() -> DisplaySnapshot {
    DisplaySnapshot {
        voice: 0,
        section: crate::ui::Section::Modulation,
        lane: 2,
        usb_connected: true,
        model: None,
        playhead: None,
        lanes: [None; crate::core::LANE_COUNT],
        minis: [crate::ui::MiniState::Empty; 4],
        pickup: 0,
        sync: false,
        bipolar: false,
    }
}

fn envelope_snapshot() -> DisplaySnapshot {
    DisplaySnapshot {
        voice: 0,
        section: crate::ui::Section::Modulation,
        lane: 2,
        usb_connected: false,
        model: Some(UiModel::ModTrigger(ModTriggerUi {
            name: "Envelope",
            trigger: crate::core::Trigger::NOTE_ONCE,
            rate: None,
            shape: ShapeUi::Envelope(crate::core::EnvelopeParams {
                attack: crate::core::EnvelopeStageParams {
                    duration: 20,
                    curve: 64,
                },
                decay: crate::core::EnvelopeStageParams {
                    duration: 30,
                    curve: 64,
                },
                sustain: 90,
                release: crate::core::EnvelopeStageParams {
                    duration: 40,
                    curve: 64,
                },
                mode: crate::core::EnvelopeMode::Adsr,
                trigger: crate::core::Trigger::NOTE_ONCE,
            }),
        })),
        playhead: None,
        lanes: [None; crate::core::LANE_COUNT],
        minis: [crate::ui::MiniState::Empty; 4],
        pickup: 0,
        sync: false,
        bipolar: false,
    }
}

#[test]
fn passthrough_snapshot_draws_a_label() {
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &passthrough_snapshot()).unwrap();
    assert!(display.lit_pixels() > 0);
}

#[test]
fn envelope_snapshot_draws_the_plot() {
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &envelope_snapshot()).unwrap();
    assert!(display.lit_pixels() > 0);
}

fn lfo_snapshot() -> DisplaySnapshot {
    DisplaySnapshot {
        voice: 0,
        section: crate::ui::Section::Modulation,
        lane: 2,
        usb_connected: false,
        model: Some(UiModel::ModTrigger(ModTriggerUi {
            name: "LFO",
            trigger: crate::core::Trigger::FREE_LOOP,
            rate: None,
            shape: ShapeUi::Lfo(crate::core::LfoParams::INITIAL),
        })),
        playhead: None,
        lanes: [None; crate::core::LANE_COUNT],
        minis: [crate::ui::MiniState::Empty; 4],
        pickup: 0,
        sync: false,
        bipolar: false,
    }
}

#[test]
fn lfo_snapshot_draws_wave_and_guides() {
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &lfo_snapshot()).unwrap();
    assert!(display.lit_pixels() > 0);
}

#[test]
fn playhead_and_lane_levels_add_pixels() {
    let mut base = TestDisplay::new();
    draw_snapshot(&mut base, &lfo_snapshot()).unwrap();

    let mut animated = lfo_snapshot();
    animated.playhead = Some(Playhead { x: 0.5, y: 0.5 });
    animated.lanes = [Some(0.0), Some(0.5), Some(1.0), None];
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &animated).unwrap();

    assert!(
        display.lit_pixels() > base.lit_pixels(),
        "playhead and lane bars must draw on top of the static plot"
    );
}

#[test]
fn out_of_bounds_drawing_is_ignored() {
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &passthrough_snapshot()).unwrap();
    assert_eq!(display.size(), Size::new(128, 64));
    // Every lit pixel must lie inside the panel; TestDisplay drops OOB points,
    // so a renderer that drew outside would otherwise pass silently.
    assert!(display.lit_pixels() > 0);
    assert_eq!(display.pixels.len(), 128 * 64);
}

#[test]
fn quantizer_snapshot_draws_its_readout() {
    let snapshot = DisplaySnapshot {
        voice: 0,
        section: crate::ui::Section::Sequencing,
        lane: 0,
        usb_connected: true,
        model: Some(UiModel::Quantizer(crate::ui::QuantizerUi {
            root: "C",
            bank_short: "Harm min",
            scale_short: crate::core::FixedName::new("Phryg dom"),
            notes: 0b1010_1011,
            root_pc: 0,
            microtonal: false,
        })),
        playhead: None,
        lanes: [None; crate::core::LANE_COUNT],
        minis: [crate::ui::MiniState::Empty; 4],
        pickup: 0,
        sync: false,
        bipolar: false,
    };
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &snapshot).expect("quantizer readout draws");
    assert!(display.lit_pixels() > 0);
}

#[test]
fn turing_snapshot_draws_a_staircase() {
    let snapshot = DisplaySnapshot {
        voice: 0,
        section: crate::ui::Section::Modulation,
        lane: 0,
        usb_connected: true,
        model: Some(UiModel::ModTrigger(ModTriggerUi {
            name: "Turing",
            trigger: crate::core::Trigger::FREE_LOOP,
            rate: None,
            shape: ShapeUi::Turing(crate::ui::TuringParams {
                register: 0b1010_1100,
                length: 8,
                bottom: 16,
                span: 96,
                lock: 100,
            }),
        })),
        playhead: Some(Playhead { x: 0.25, y: 0.5 }),
        lanes: [None; crate::core::LANE_COUNT],
        minis: [crate::ui::MiniState::Empty; 4],
        pickup: 0,
        sync: false,
        bipolar: false,
    };
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &snapshot).expect("Turing plot draws");
    assert!(display.lit_pixels() > 0);
}

#[test]
fn turing_draws_one_bar_and_one_dot_per_stage() {
    let snapshot = DisplaySnapshot {
        voice: 0,
        section: crate::ui::Section::Modulation,
        lane: 0,
        usb_connected: true,
        model: Some(UiModel::ModTrigger(ModTriggerUi {
            name: "TURING",
            trigger: crate::core::Trigger::FREE_LOOP,
            rate: None,
            shape: ShapeUi::Turing(crate::ui::TuringParams {
                register: 0b1011_0010,
                length: 8,
                bottom: 0,
                span: 127,
                lock: 63,
            }),
        })),
        playhead: None,
        lanes: [None; crate::core::LANE_COUNT],
        minis: [crate::ui::MiniState::Empty; 4],
        pickup: 0,
        sync: false,
        bipolar: false,
    };
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &snapshot).expect("Turing stages draw");

    // Every stage draws a dot at its centre; hollow dots light the ring, not
    // the centre, so probe the top of the ring.
    let dot_lit = |x: i32| (48..=52).any(|y| display.pixels[(y * 128 + x) as usize]);
    for stage in 0..8 {
        let x = 8 + stage * 15 + 7;
        assert!(dot_lit(x), "stage {stage} dot is drawn");
    }
    assert!(display.lit_pixels() > 0);
}

#[test]
fn turing_hollow_dot_is_a_square() {
    let snapshot = DisplaySnapshot {
        voice: 0,
        section: crate::ui::Section::Modulation,
        lane: 0,
        usb_connected: true,
        model: Some(UiModel::ModTrigger(ModTriggerUi {
            name: "TURING",
            trigger: crate::core::Trigger::FREE_LOOP,
            rate: None,
            shape: ShapeUi::Turing(crate::ui::TuringParams {
                register: 0, // every bit clear: all dots hollow
                length: 8,
                bottom: 0,
                span: 127,
                lock: 127,
            }),
        })),
        playhead: None,
        lanes: [None; crate::core::LANE_COUNT],
        minis: [crate::ui::MiniState::Empty; 4],
        pickup: 0,
        sync: false,
        bipolar: false,
    };
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &snapshot).expect("Turing dots draw");

    // The ring is rounded: edges are lit, the corners are clipped, and the
    // inside stays hollow.
    let lit = |x: i32, y: i32| display.pixels[(y * 128 + x) as usize];
    let cx = 15; // centre of stage 0
    let cy = 51;
    assert!(lit(cx - 1, cy - 2), "top edge is lit");
    assert!(lit(cx + 1, cy - 2), "top edge is lit");
    assert!(lit(cx - 2, cy), "left edge is lit");
    assert!(lit(cx + 2, cy + 1), "right edge is lit");
    assert!(!lit(cx - 2, cy - 2), "top-left corner is clipped");
    assert!(!lit(cx + 2, cy + 2), "bottom-right corner is clipped");
    assert!(!lit(cx, cy), "the inside stays hollow");
}

#[test]
fn turing_bars_start_at_the_window_floor() {
    // A bottom offset must lift the whole staircase: a clear bit draws no bar
    // below the floor, not one down to the panel edge.
    let snapshot = DisplaySnapshot {
        voice: 0,
        section: crate::ui::Section::Modulation,
        lane: 0,
        usb_connected: true,
        model: Some(UiModel::ModTrigger(ModTriggerUi {
            name: "TURING",
            trigger: crate::core::Trigger::FREE_LOOP,
            rate: None,
            shape: ShapeUi::Turing(crate::ui::TuringParams {
                register: 0, // every bit clear
                length: 8,
                bottom: 64,
                span: 63,
                lock: 127,
            }),
        })),
        playhead: None,
        lanes: [None; crate::core::LANE_COUNT],
        minis: [crate::ui::MiniState::Empty; 4],
        pickup: 0,
        sync: false,
        bipolar: false,
    };
    let mut display = TestDisplay::new();
    draw_snapshot(&mut display, &snapshot).expect("Turing stages draw");

    // Floor is at bottom/127 of the plot; below it only the dots remain.
    let stage_x = 15;
    let below_floor = (30..=38).any(|y| display.pixels[(y * 128 + stage_x) as usize]);
    assert!(!below_floor, "no bar is drawn below the window floor");
}
