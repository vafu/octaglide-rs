//! Scale catalog: cents-based scale definitions and quantisation.
//!
//! The bank schema (which banks exist, how many scales each holds, what they
//! are called) is compile-time data in [`bank`]. Only the scale contents are
//! installed at runtime, starting from the built-in catalog.

mod bank;
mod builtin;
mod def;
mod library;
mod quantize;

pub use self::bank::{BANK_COUNT, BANKS};
pub use self::def::{FixedName, MAX_NAME, ScaleDef};
pub use self::library::ScaleLibrary;
pub use self::quantize::{nearest_pitch, split_key_detune};

/// Root names, indexed by semitones above the MIDI origin.
pub const ROOT_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Number of selectable roots (one semitone each).
pub const ROOT_COUNT: u8 = ROOT_NAMES.len() as u8;

#[cfg(test)]
mod test;
