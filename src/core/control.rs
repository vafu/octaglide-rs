//! Normalize hardware values and consumer control settings.

const U16_MAX: u16 = u16::MAX;
const ADC_10BIT_MAX: u16 = 1023;

/// Normalized resolution used by consumer parameters.
pub const CONTROL_MAX: u8 = 127;

pub fn normalize_adc_10bit(value: u16) -> u16 {
    normalize_u16(value, ADC_10BIT_MAX)
}

pub fn normalize_u16(value: u16, max: u16) -> u16 {
    if max == 0 {
        return 0;
    }

    ((value.min(max) as u32 * U16_MAX as u32) / max as u32) as u16
}

/// Quantizes a 0..=1 control to its 7-bit parameter value.
pub fn to_u8(value: f32) -> u8 {
    libm::roundf(value.clamp(0.0, 1.0) * CONTROL_MAX as f32) as u8
}

/// Reads a 7-bit parameter back as a 0..=1 control value.
pub fn from_u8(value: u8) -> f32 {
    value.min(CONTROL_MAX) as f32 / CONTROL_MAX as f32
}

/// Quantizes a 16-bit hardware control straight to its 7-bit value.
pub fn u16_to_u8(value: u16) -> u8 {
    to_u8(value as f32 / U16_MAX as f32)
}
