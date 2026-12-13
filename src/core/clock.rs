//! Platform-provided time source for animation and input timing.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Default core tick. Runtime-adjustable for hardware limit testing.
pub const DEFAULT_TICK_MS: u32 = 10;

static TICK_MS: AtomicU32 = AtomicU32::new(DEFAULT_TICK_MS);
static LANE_HIRES: AtomicBool = AtomicBool::new(false);

pub fn tick_ms() -> u32 {
    TICK_MS.load(Ordering::Relaxed)
}

pub fn lane_hires() -> bool {
    LANE_HIRES.load(Ordering::Relaxed)
}

pub fn set_lane_hires(on: bool) {
    LANE_HIRES.store(on, Ordering::Relaxed);
}

pub fn set_tick_ms(ms: u32) {
    TICK_MS.store(ms.clamp(1, 100), Ordering::Relaxed);
}

/// Millisecond clock supplied by the platform runtime.
pub trait Clock {
    /// Current time in milliseconds since startup.
    fn now_ms() -> u32;

    /// Wait for the requested number of milliseconds.
    async fn delay_ms(ms: u32);
}
