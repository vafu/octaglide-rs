//! Turing machine internals.

use super::super::rate::Rate;
use super::{Turing, TuringControl};
use crate::core::{Controllable, Modulation};

const PERIOD_MS: u32 = 10_000; // speed 0 -> 0.1 Hz
const LOCKED: f32 = 1.0;
const MOBIUS: f32 = 0.0;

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
    };
    assert!((slow.hz() - 0.1).abs() < 1e-6);
    let fast = Rate {
        speed: 127,
        speed_mult: 127,
    };
    assert!((fast.hz() - 640.0).abs() < 1e-3);
    assert!((fast.period_ms() - 1.5625).abs() < 1e-3);
}

#[test]
fn locked_loop_repeats_after_its_length() {
    let mut turing = slow_turing(0.0, LOCKED); // length 1? see below
    turing.set_control(1, (8.0 - 1.0) / 31.0);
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
    let mut turing = slow_turing((8.0 - 1.0) / 31.0, MOBIUS);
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
    let mut turing = slow_turing((16.0 - 1.0) / 31.0, LOCKED);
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
    turing.set_control(1, (8.0 - 1.0) / 31.0);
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
    let mut turing = slow_turing((8.0 - 1.0) / 31.0, LOCKED);
    turing.set_control(0, 1.0); // full span
    turing.set_control(4, 0.0); // no bottom

    // Only the newest bit set: it carries the MSB weight.
    turing.set_register(0b0000_0001);
    assert!((turing.level() - 128.0 / 255.0).abs() < 1e-6);

    // Only the oldest of the eight read stages set: it carries the LSB.
    turing.set_register(0b1000_0000);
    assert!((turing.level() - 1.0 / 255.0).abs() < 1e-6);
}

#[test]
fn short_loops_keep_full_resolution() {
    let mut turing = slow_turing((4.0 - 1.0) / 31.0, LOCKED);
    turing.set_control(0, 1.0);
    turing.set_control(4, 0.0);

    turing.set_register(0b1111);
    assert!(
        (turing.level() - 1.0).abs() < 1e-6,
        "four set bits reach the top"
    );
    turing.set_register(0b0000);
    assert_eq!(turing.level(), 0.0);
    // A 4-step loop spans the whole window; the old 8-bit read gave 1/255.
    turing.set_register(0b0001);
    assert!((turing.level() - 8.0 / 15.0).abs() < 1e-6);
}

#[test]
fn locked_loop_emits_a_repeating_cv_sequence() {
    let mut turing = slow_turing((8.0 - 1.0) / 31.0, LOCKED);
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
    let mut turing = slow_turing((2.0 - 1.0) / 31.0, MOBIUS);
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
    let mut turing = slow_turing((8.0 - 1.0) / 31.0, LOCKED);
    turing.set_register(0b0000_0000);
    turing.set_control(1, (2.0 - 1.0) / 31.0); // length 2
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
fn length_one_is_binary_by_construction() {
    let mut turing = slow_turing((1.0 - 1.0) / 31.0, MOBIUS);
    assert_eq!(turing.length(), 1);
    let mut seen = [false; 2];
    for _ in 0..8 {
        step(&mut turing);
        let level = turing.level();
        assert!(level == 0.0 || level == 1.0, "one bit yields two levels");
        seen[level as usize] = true;
    }
    assert!(seen[0] && seen[1], "a one-bit Mobius loop toggles");
}

