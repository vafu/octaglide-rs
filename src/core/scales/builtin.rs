//! The compiled-in scale catalog.

use super::bank::{BANK_COUNT, BANKS, MAX_SCALES, first};
use super::def::ScaleDef;

/// Materializes every declared bank slot at compile time.
///
/// Built-in banks rotate their parent; banks without a parent (user slots)
/// are seeded with the first built-in bank so no declared slot is unplayable.
pub(super) const fn builtin_scales() -> [ScaleDef; MAX_SCALES] {
    let mut scales = [ScaleDef::EMPTY; MAX_SCALES];
    let mut bank_index = 0;
    while bank_index < BANK_COUNT {
        let bank = &BANKS[bank_index];
        let source = if bank.is_builtin() { bank } else { &BANKS[0] };
        let mut mode = 0;
        while mode < bank.count() {
            scales[first(bank_index) + mode] =
                ScaleDef::from_mode(
                    source.parent,
                    source.period_cents,
                    bank.modes[mode].0,
                    bank.modes[mode].1,
                    mode,
                );
            mode += 1;
        }
        bank_index += 1;
    }
    scales
}
