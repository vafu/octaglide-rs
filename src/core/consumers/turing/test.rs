//! Turing machine internals.

use super::super::rate::Rate;
use super::{Turing, TuringControl};
use crate::core::{Controllable, Modulation};

const PERIOD_MS: u32 = 10_000; // speed 0 -> 0.1 Hz
const LOCKED: f32 = 1.0;
const MOBIUS: f32 = 0.0;

/// Slider value that selects loop length `n` (2..=16).
fn len_value(n: u8) -> f32 {
    (n - 2) as f32 / 14.0
}

/// A slow, sharp, free-running Turing whose first step has already fired.
fn slow_turing(length: f32, lock: f32) -> Turing {
    let mut turing = Turing::new();
    turing.set_control(3, 0.0); // speed
    turing.set_control(7, 0.0); // multiplier
    turing.set_control(6, 0.0); // sharp edges
    turing.set_control(1, length); // loop length
    turing.set_control(2, lock);
    turing.set_looping(true);
    turing.start();
    turing.advance(0); // consume the step queued by start
    turing
}

fn step(turing: &mut Turing) {
    turing.advance(PERIOD_MS);
}

#[test]
fn rate_matches_the_lfo_curve() {
    let slow = Rate {
        speed: 0,
        speed_mult: 0,
        sync: false,
    };
    assert!((slow.hz() - 0.1).abs() < 1e-6);
    let fast = Rate {
        speed: 127,
        speed_mult: 127,
        sync: false,
    };
    assert!((fast.hz() - 640.0).abs() < 1e-3);
    assert!((fast.period_ms(crate::core::ClockState::UNKNOWN) - 1.5625).abs() < 1e-3);
}

#[test]
fn locked_loop_repeats_after_its_length() {
    let mut turing = slow_turing(len_value(8), LOCKED);
    turing.set_register(0b1010_1100);
    let start = turing.state().register;
    for _ in 0..8 {
        step(&mut turing);
    }
    assert_eq!(
        turing.state().register,
        start,
        "an 8-bit locked loop repeats"
    );
}

#[test]
fn mobius_feedback_inverts_every_bit() {
    let mut turing = slow_turing(len_value(8), MOBIUS);
    turing.set_register(0b1010_1100);
    let start = turing.state().register;
    for _ in 0..8 {
        step(&mut turing);
    }
    assert_eq!(
        turing.state().register,
        !start & 0xFF,
        "every bit inverts after one loop"
    );
    for _ in 0..8 {
        step(&mut turing);
    }
    assert_eq!(turing.state().register, start, "the second loop returns");
}

#[test]
fn length_changes_the_feedback_tap() {
    let mut turing = slow_turing(len_value(16), LOCKED);
    assert_eq!(turing.length(), 16);
    turing.set_register(0b0011_0101_1010_1100);
    let start = turing.state().register;
    for _ in 0..16 {
        step(&mut turing);
    }
    assert_eq!(turing.state().register, start, "a 16-step loop repeats");
}

#[test]
fn lock_sets_the_flip_probability() {
    let mut turing = slow_turing(1.0, LOCKED);
    assert_eq!(turing.flip_probability(), 0.0, "5pm locks the loop");
    turing.set_control(2, MOBIUS);
    assert!(
        (turing.flip_probability() - 1.0).abs() < 1e-6,
        "7pm inverts"
    );
    // Noon is the panel's midpoint: five bits in ten flip.
    turing.set_control(2, 0.5);
    assert!((turing.flip_probability() - 0.5).abs() < 0.01);
}

#[test]
fn window_clamps_to_bottom_and_top() {
    let mut turing = slow_turing(1.0, LOCKED);
    turing.set_control(0, 0.0); // span 0
    turing.set_control(4, 1.0); // bottom max
    assert_eq!(turing.window.apply(0.0), 1.0);
    turing.set_control(4, 0.0);
    assert_eq!(turing.window.apply(1.0), 0.0);
    turing.set_control(0, 1.0);
    assert!((turing.window.apply(0.5) - 0.5).abs() < 1e-6);
}

#[test]
fn smoothing_slews_between_steps() {
    let mut turing = Turing::new();
    turing.set_control(3, 0.0); // speed 0 -> 10000 ms period
    turing.set_control(7, 0.0);
    turing.set_control(6, 1.0); // smoothing max
    turing.set_control(1, len_value(8));
    turing.set_control(2, LOCKED);
    turing.set_register(0b1010_1010);
    turing.set_looping(true);
    turing.start(); // current follows the register target
    turing.advance(0); // one shift changes the target, slew stays put

    let before = turing.level();
    turing.advance(PERIOD_MS / 8);
    let after = turing.level();
    assert!(after != before, "smoothing moved the level");
    assert!(after != turing.target, "one half-step does not arrive");
}

#[test]
fn control_map_is_the_documented_addresses() {
    let turing = Turing::new();
    for address in 0..8u8 {
        let declared = turing.control_slot_value(address).is_some();
        let expected = !matches!(address, 5);
        assert_eq!(declared, expected, "address {address}");
    }
    assert!(
        turing.control_slot_value(5).is_none(),
        "address 5 is reserved"
    );
}

#[test]
fn newest_bit_is_the_most_significant() {
    let mut turing = slow_turing(len_value(8), LOCKED);
    turing.set_control(0, 1.0); // full span
    turing.set_control(4, 0.0); // no bottom

    // Only the newest bit set: it carries the MSB weight.
    turing.set_register(0b0000_0001);
    turing.snap();
    assert!((turing.level() - 128.0 / 255.0).abs() < 1e-6);

    // Only the oldest of the eight read stages set: it carries the LSB.
    turing.set_register(0b1000_0000);
    turing.snap();
    assert!((turing.level() - 1.0 / 255.0).abs() < 1e-6);
}

#[test]
fn short_loops_keep_full_resolution() {
    let mut turing = slow_turing(len_value(4), LOCKED);
    turing.set_control(0, 1.0);
    turing.set_control(4, 0.0);

    turing.set_register(0b1111);
    turing.snap();
    assert!(
        (turing.level() - 1.0).abs() < 1e-6,
        "four set bits reach the top"
    );
    turing.set_register(0b0000);
    turing.snap();
    assert_eq!(turing.level(), 0.0);
    // A 4-step loop spans the whole window; the old 8-bit read gave 1/255.
    turing.set_register(0b0001);
    turing.snap();
    assert!((turing.level() - 8.0 / 15.0).abs() < 1e-6);
}

#[test]
fn locked_loop_emits_a_repeating_cv_sequence() {
    let mut turing = slow_turing(len_value(8), LOCKED);
    let mut levels = [0.0f32; 8];
    for level in levels.iter_mut() {
        step(&mut turing);
        *level = turing.level();
    }
    let mut again = [0.0f32; 8];
    for level in again.iter_mut() {
        step(&mut turing);
        *level = turing.level();
    }
    assert_eq!(levels, again, "the emitted CV repeats with the loop");
    assert!(
        levels.iter().any(|level| *level != levels[0]),
        "the loop is not a constant"
    );
}

#[test]
fn short_mobius_loop_doubles_to_two_periods() {
    // Length 2 with every bit inverted: the register alternates through four
    // states, so the CV repeats every 2*length steps, not every length.
    let mut turing = slow_turing(len_value(2), MOBIUS);
    assert_eq!(turing.length(), 2);
    let mut levels = [0.0f32; 4];
    for level in levels.iter_mut() {
        step(&mut turing);
        *level = turing.level();
    }
    assert_ne!(levels[0], levels[2], "the second half is the complement");
    let mut again = [0.0f32; 4];
    for level in again.iter_mut() {
        step(&mut turing);
        *level = turing.level();
    }
    assert_eq!(
        levels, again,
        "the Mobius loop repeats after 2*length steps"
    );
}

#[test]
fn shrinking_length_avoids_a_dead_locked_loop() {
    // Lock the machine, then shrink the loop. Masking alone can leave an
    // all-zero (or all-one) pattern, which a locked loop would copy forever.
    let mut turing = slow_turing(len_value(8), LOCKED);
    turing.set_register(0b0000_0000);
    turing.set_control(1, len_value(2)); // length 2
    turing.set_control(2, LOCKED); // and lock it
    assert_eq!(turing.length(), 2);

    let mut levels = [0.0f32; 2];
    for level in levels.iter_mut() {
        step(&mut turing);
        *level = turing.level();
    }
    assert!(
        levels[0] != levels[1],
        "a locked loop of length 2 must alternate, got {levels:?}"
    );
}

#[test]
fn length_control_spans_two_to_sixteen() {
    let mut turing = Turing::new();
    turing.set_control(1, 0.0);
    assert_eq!(turing.length(), 2, "the tap starts at two steps");
    turing.set_control(1, 1.0);
    assert_eq!(turing.length(), 16, "the tap ends at sixteen steps");
    // Readback round-trips so the slider can pick the value up.
    for n in 2..=16u8 {
        turing.set_control(1, len_value(n));
        assert_eq!(turing.length(), n);
        let read = turing.control_slot_value(1).expect("length address");
        assert!((read - len_value(n)).abs() < 1e-6);
    }
}

#[test]
fn mobius_doubles_a_full_sixteen_step_loop() {
    let mut turing = slow_turing(len_value(16), MOBIUS);
    assert_eq!(turing.length(), 16);
    turing.set_register(0x1234);
    let start = turing.state().register;
    for _ in 0..16 {
        step(&mut turing);
    }
    assert_eq!(
        turing.state().register,
        !start & 0xFFFF,
        "the second half inverts"
    );
    for _ in 0..16 {
        step(&mut turing);
    }
    assert_eq!(
        turing.state().register,
        start,
        "the full period is 32 steps"
    );
}

#[test]
fn smoothing_zero_is_instant() {
    let mut turing = slow_turing(len_value(8), LOCKED);
    turing.set_control(6, 0.0); // no smoothing
    turing.set_register(0b0000_0000);
    turing.set_looping(true);
    turing.start();
    turing.advance(0);
    // Force a large target change and advance one tick.
    turing.set_register(0b1111_1111);
    turing.advance(1);
    assert!(
        (turing.level() - 1.0).abs() < 1e-6,
        "no smoothing jumps straight to the target"
    );
}

#[test]
fn smoothing_max_ramps_across_the_step() {
    let mut turing = slow_turing(len_value(8), LOCKED);
    turing.set_control(6, 1.0); // maximum smoothing
    turing.set_register(0b0000_0000);
    turing.set_looping(true);
    turing.start();
    turing.advance(0);

    // Target jumps to full scale at this step.
    turing.set_register(0b1111_1111);
    turing.advance(0);
    let start = turing.level();

    // Half a step later the ramp is near the midpoint, not at the target.
    turing.advance(PERIOD_MS / 2);
    let mid = turing.level();
    assert!(
        (mid - 0.5).abs() < 0.15,
        "half a step lands near the midpoint, got {mid}"
    );
    assert!(mid > start, "the ramp is rising");
}

#[test]
fn smoothing_is_tempo_relative() {
    // The same smoothness must finish the ramp at the step, whatever the clock.
    for speed in [0.0f32, 0.5] {
        let mut turing = Turing::new();
        turing.set_control(3, speed); // clock speed
        turing.set_control(7, 0.0);
        turing.set_control(6, 1.0); // max smoothing
        turing.set_control(1, len_value(8));
        turing.set_control(2, LOCKED);
        turing.set_register(0b0000_0000);
        turing.set_looping(true);
        turing.start();
        turing.advance(0);

        let period = turing.rate.period_ms(crate::core::ClockState::UNKNOWN);
        turing.set_register(0b1111_1111);
        turing.advance(0);
        // Just before the next clock the ramp has arrived.
        turing.advance(period as u32 - 1);
        assert!(
            turing.level() > 0.9,
            "speed {speed}: ramp reaches the target at the step, got {}",
            turing.level()
        );
    }
}

#[test]
fn synced_period_follows_the_division_and_tempo() {
    // 1/4 note at 120 BPM is 500 ms; each multiplier halves it.
    let quarter = (0..128u8)
        .find(|speed| crate::core::division_for(*speed).label == "1/4")
        .expect("1/4 division is reachable");
    let rate = Rate {
        speed: quarter,
        speed_mult: 0,
        sync: true,
    };
    let clock = crate::core::ClockState {
        bpm: 120.0,
        running: true,
        beats: 0.0,
    };
    assert!((rate.period_ms(clock) - 500.0).abs() < 1.0);

    let double = Rate {
        speed_mult: 43, // 2x
        ..rate
    };
    assert!((double.period_ms(clock) - 250.0).abs() < 1.0);

    // A different tempo scales the same division.
    let fast = crate::core::ClockState {
        bpm: 240.0,
        running: true,
        beats: 0.0,
    };
    assert!((rate.period_ms(fast) - 250.0).abs() < 1.0);
}

#[test]
fn transport_stop_holds_a_synced_loop() {
    let mut turing = slow_turing(len_value(8), LOCKED);
    turing.set_control(3, 1.0); // fastest division, so a step would happen
    turing.set_sync(true);
    turing.set_clock(crate::core::ClockState {
        bpm: 120.0,
        running: false,
        beats: 0.0,
    });
    let before = turing.state().register;
    turing.advance(200);
    assert_eq!(turing.state().register, before, "a stopped transport holds");

    // The same advance steps once the transport runs.
    turing.set_clock(crate::core::ClockState {
        bpm: 120.0,
        running: true,
        beats: 0.0,
    });
    turing.advance(200);
    assert_ne!(turing.state().register, before, "running advances");
}

#[test]
fn transport_start_aligns_the_loop() {
    let mut turing = slow_turing(len_value(8), LOCKED);
    turing.set_sync(true);
    turing.set_clock(crate::core::ClockState {
        bpm: 120.0,
        running: true,
        beats: 0.0,
    });
    for _ in 0..4 {
        turing.advance(200);
    }
    turing.reset_clock();
    assert_eq!(turing.state().step, 0);
}

#[test]
fn synced_speed_direction_matches_free_mode() {
    // Bottom of the slider is slow, top is fast, in both modes.
    assert_eq!(crate::core::division_for(0).label, "4 bars");
    assert_eq!(crate::core::division_for(127).label, "1/64");
    let clock = crate::core::ClockState {
        bpm: 120.0,
        running: true,
        beats: 0.0,
    };
    let slow = Rate {
        speed: 0,
        speed_mult: 0,
        sync: true,
    };
    let fast = Rate {
        speed: 127,
        speed_mult: 0,
        sync: true,
    };
    assert!(slow.period_ms(clock) > fast.period_ms(clock));
}

#[test]
fn enabling_sync_snaps_the_step_to_the_beat_grid() {
    let quarter = (0..128u8)
        .find(|speed| crate::core::division_for(*speed).label == "1/4")
        .expect("1/4 division is reachable");
    let mut turing = Turing::new();
    turing.set_control(3, quarter as f32 / 127.0);
    turing.set_control(7, 0.0);
    turing.set_control(1, len_value(8));
    // 0.3 beats into the transport: a 1/4 step is 0.3 of the way (150 ms).
    turing.set_clock(crate::core::ClockState {
        bpm: 120.0,
        running: true,
        beats: 0.3,
    });
    turing.set_sync(true);
    assert!(
        (turing.elapsed_ms - 150.0).abs() < 1.0,
        "elapsed was {}",
        turing.elapsed_ms
    );
}
