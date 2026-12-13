//! Low-overhead timing maxima for the USB host path.

use core::sync::atomic::{AtomicU32, Ordering};

use rtic_monotonics::{Monotonic, systick::Systick};

static ISR_MAX_US: AtomicU32 = AtomicU32::new(0);
static SEND_MAX_US: AtomicU32 = AtomicU32::new(0);
static TASK_MAX_US: AtomicU32 = AtomicU32::new(0);

pub fn now_us() -> u32 {
    Systick::now().duration_since_epoch().to_micros()
}

pub fn note_isr(us: u32) {
    ISR_MAX_US.fetch_max(us, Ordering::Relaxed);
}

pub fn note_send(us: u32) {
    SEND_MAX_US.fetch_max(us, Ordering::Relaxed);
}

pub fn note_task(us: u32) {
    TASK_MAX_US.fetch_max(us, Ordering::Relaxed);
}

pub fn take() -> (u32, u32, u32) {
    (
        ISR_MAX_US.swap(0, Ordering::Relaxed),
        SEND_MAX_US.swap(0, Ordering::Relaxed),
        TASK_MAX_US.swap(0, Ordering::Relaxed),
    )
}
