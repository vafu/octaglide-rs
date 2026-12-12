//! Nearest-pitch search and key/detune splitting.

use super::def::ScaleDef;

/// Nearest pitch in cents to `input_cents`, across every period of `def`.
///
/// Ties resolve downward (the lower pitch wins), so the result is stable for
/// notes exactly between two scale degrees.
pub fn nearest_pitch(def: &ScaleDef, root_cents: i32, input_cents: i32) -> i32 {
    let len = def.len();
    let period = def.period_cents as i32;
    if len == 0 || period <= 0 {
        return input_cents;
    }
    let max_degree = (0..len).filter_map(|i| def.degree(i)).max().unwrap_or(0) as i32;

    let rel = input_cents - root_cents;
    let low_period = div_floor(rel - max_degree, period) - 1;
    let high_period = div_floor(rel + max_degree, period) + 1;

    let mut best = i32::MAX;
    let mut best_pitch = input_cents;
    let mut k = low_period;
    while k <= high_period {
        let base = root_cents + k * period;
        for i in 0..len {
            let pitch = base + def.degree(i).unwrap_or(0) as i32;
            let distance = (pitch - input_cents).abs();
            if distance < best || (distance == best && pitch < best_pitch) {
                best = distance;
                best_pitch = pitch;
            }
        }
        k += 1;
    }
    best_pitch
}

/// Splits a pitch in cents into a MIDI key and the residue in cents.
///
/// The key is clamped to `0..=127`, so a pitch outside the MIDI range loses
/// its residue at the boundary.
pub fn split_key_detune(cents: i32) -> (u8, i16) {
    let key = div_round(cents, 100).clamp(0, 127);
    let detune = (cents - key * 100).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    (key as u8, detune)
}

fn div_floor(a: i32, b: i32) -> i32 {
    let q = a / b;
    if a % b != 0 && (a < 0) != (b < 0) {
        q - 1
    } else {
        q
    }
}

fn div_round(a: i32, b: i32) -> i32 {
    if a >= 0 {
        (a + b / 2) / b
    } else {
        -((-a + b / 2) / b)
    }
}
