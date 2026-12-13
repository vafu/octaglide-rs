//! Musical time: tempo, transport, and the MIDI clock that derives it.

use core::sync::atomic::{AtomicU32, AtomicU8, Ordering};

/// MIDI timing clocks per quarter note.
pub const MIDI_PPQN: u32 = 24;

/// Transport events and the 24-PPQN tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockKind {
    Tick,
    Start,
    Continue,
    Stop,
}

/// The clock as consumers see it: a tempo and whether it is running.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClockState {
    pub bpm: f32,
    pub running: bool,
    /// Quarter-note beats since the transport started.
    pub beats: f32,
}

impl ClockState {
    /// No clock has been seen yet: no tempo and nothing running.
    pub const UNKNOWN: Self = Self {
        bpm: 0.0,
        running: false,
        beats: 0.0,
    };

    /// Musical beats elapsed over `delta_ms` of wall time.
    pub fn beats(self, delta_ms: u32) -> f32 {
        if !self.running {
            0.0
        } else {
            delta_ms as f32 * self.bpm / 60_000.0
        }
    }
}

/// Shared hardware-clock position.
///
/// The MIDI transport writes this as clock bytes arrive; the core reads a
/// snapshot once per tick. Moving the tick stream out of the event channel
/// keeps 24-PPQN traffic from crowding out notes, controls, and buttons.
#[derive(Debug)]
pub struct ClockShared {
    ticks: AtomicU32,
    running: AtomicU8,
    generation: AtomicU32,
}

/// One consistent read of [`ClockShared`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockSnapshot {
    /// Ticks since the last Start.
    pub ticks: u32,
    pub running: bool,
    /// Incremented by Start so the core can rebase and reset lanes.
    pub generation: u32,
}

impl ClockShared {
    pub const fn new() -> Self {
        Self {
            ticks: AtomicU32::new(0),
            running: AtomicU8::new(0),
            generation: AtomicU32::new(0),
        }
    }

    pub fn tick(&self) {
        self.ticks.fetch_add(1, Ordering::Relaxed);
        self.running.store(1, Ordering::Release);
    }

    pub fn start(&self) {
        self.ticks.store(0, Ordering::Relaxed);
        self.running.store(1, Ordering::Release);
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub fn continue_(&self) {
        self.running.store(1, Ordering::Release);
    }

    pub fn stop(&self) {
        self.running.store(0, Ordering::Release);
    }

    pub fn snapshot(&self) -> ClockSnapshot {
        ClockSnapshot {
            ticks: self.ticks.load(Ordering::Acquire),
            running: self.running.load(Ordering::Acquire) != 0,
            generation: self.generation.load(Ordering::Acquire),
        }
    }
}

impl Default for ClockShared {
    fn default() -> Self {
        Self::new()
    }
}

/// Where musical time comes from.
///
/// Consumers never call this directly; `Core` snapshots it into a
/// [`ClockState`] once per tick. An internal clock or an analog clock can
/// implement the same trait later, so sequencer modes can share it.
pub trait ClockSource {
    fn state(&self) -> ClockState;
}

/// MIDI 24-PPQN clock.
///
/// Tempo is derived from the number of ticks observed over wall time, not from
/// per-message timestamps: the event queue can deliver a burst of clock bytes
/// at once, which would make intervals look meaningless.
#[derive(Debug)]
pub struct MidiClock {
    bpm: f32,
    running: bool,
    beats: f32,
    /// Set once a Start/Continue/Stop was seen; before that, clock ticks alone
    /// imply the source is running.
    transport_seen: bool,
    ticks: u32,
    elapsed_ms: u32,
    /// Last shared-clock generation, used to notice a transport Start.
    generation: u32,
    /// Last absolute tick count read from the shared clock.
    last_ticks: u32,
}

impl MidiClock {
    pub const fn new() -> Self {
        Self {
            bpm: 0.0,
            running: false,
            beats: 0.0,
            transport_seen: false,
            ticks: 0,
            elapsed_ms: 0,
            generation: 0,
            last_ticks: 0,
        }
    }

    pub fn bpm(&self) -> f32 {
        self.bpm
    }

    pub fn on_event(&mut self, kind: ClockKind, _at_ms: u32) {
        match kind {
            ClockKind::Tick => {
                self.ticks = self.ticks.saturating_add(1);
                if !self.transport_seen {
                    self.running = true;
                }
                if self.running {
                    self.beats += 1.0 / MIDI_PPQN as f32;
                }
            }
            ClockKind::Start => {
                self.running = true;
                self.transport_seen = true;
                self.ticks = 0;
                self.elapsed_ms = 0;
                self.beats = 0.0;
            }
            ClockKind::Continue => {
                self.running = true;
                self.transport_seen = true;
            }
            ClockKind::Stop => {
                self.running = false;
                self.transport_seen = true;
            }
        }
    }

    /// Pulls the shared clock position into the tempo estimate.
    ///
    /// Returns true when a Start was observed, so the caller can reset lanes.
    pub fn sync(&mut self, snapshot: ClockSnapshot, delta_ms: u32) -> bool {
        if snapshot.generation != self.generation {
            self.generation = snapshot.generation;
            self.last_ticks = snapshot.ticks;
            self.ticks = 0;
            self.elapsed_ms = 0;
            self.beats = 0.0;
            self.running = snapshot.running;
            self.transport_seen = true;
            return true;
        }

        let delta = snapshot.ticks.wrapping_sub(self.last_ticks);
        self.last_ticks = snapshot.ticks;
        self.running = snapshot.running;
        self.beats = snapshot.ticks as f32 / MIDI_PPQN as f32;
        if !self.running {
            return false;
        }
        self.ticks = self.ticks.saturating_add(delta);
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms);
        if self.elapsed_ms >= 250 {
            if self.ticks > 0 {
                let bpm =
                    self.ticks as f32 * 60_000.0 / (MIDI_PPQN as f32 * self.elapsed_ms as f32);
                self.bpm = if self.bpm > 0.0 {
                    (self.bpm + bpm) * 0.5
                } else {
                    bpm
                };
            }
            self.ticks = 0;
            self.elapsed_ms = 0;
        }
        false
    }

    /// Folds wall time into the tempo estimate; call once per core tick.
    pub fn advance(&mut self, delta_ms: u32) {
        if !self.running {
            return;
        }
        self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms);
        if self.elapsed_ms < 250 {
            return;
        }
        if self.ticks > 0 {
            let bpm = self.ticks as f32 * 60_000.0 / (MIDI_PPQN as f32 * self.elapsed_ms as f32);
            self.bpm = if self.bpm > 0.0 {
                (self.bpm + bpm) * 0.5
            } else {
                bpm
            };
        }
        self.ticks = 0;
        self.elapsed_ms = 0;
    }
}

impl Default for MidiClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ClockSource for MidiClock {
    fn state(&self) -> ClockState {
        ClockState {
            bpm: self.bpm,
            running: self.running,
            beats: self.beats,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_clock_updates_tempo_and_beats() {
        let mut clock = MidiClock::new();
        assert!(!clock.sync(
            ClockSnapshot {
                ticks: 12,
                running: true,
                generation: 0,
            },
            250
        ));
        assert!((clock.bpm() - 120.0).abs() < 1.0, "bpm {}", clock.bpm());
        assert!((clock.state().beats - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_start_generation_rebases_the_position() {
        let mut clock = MidiClock::new();
        clock.sync(
            ClockSnapshot {
                ticks: 48,
                running: true,
                generation: 0,
            },
            5,
        );
        assert!(clock.sync(
            ClockSnapshot {
                ticks: 0,
                running: true,
                generation: 1,
            },
            5
        ));
        assert_eq!(clock.state().beats, 0.0);
    }

    #[test]
    fn starts_without_a_clock() {
        let clock = MidiClock::new();
        assert_eq!(clock.bpm(), 0.0);
        assert!(!clock.state().running);
    }

    #[test]
    fn estimates_120_bpm_from_ticks_over_time() {
        let mut clock = MidiClock::new();
        // 12 ticks per 250 ms is 120 BPM at 24 PPQN.
        for _ in 0..12 {
            clock.on_event(ClockKind::Tick, 0);
        }
        clock.advance(250);
        assert!((clock.bpm() - 120.0).abs() < 1.0, "bpm {}", clock.bpm());
        for _ in 0..12 {
            clock.on_event(ClockKind::Tick, 0);
        }
        clock.advance(250);
        assert!((clock.bpm() - 120.0).abs() < 1.0, "bpm {}", clock.bpm());
    }

    #[test]
    fn clock_alone_implies_running_until_a_transport_arrives() {
        let mut clock = MidiClock::new();
        clock.on_event(ClockKind::Tick, 0);
        assert!(clock.state().running);
        clock.on_event(ClockKind::Stop, 0);
        assert!(!clock.state().running);
        clock.on_event(ClockKind::Start, 0);
        assert!(clock.state().running);
    }

    #[test]
    fn beats_are_tempo_relative() {
        let clock = ClockState {
            bpm: 120.0,
            running: true,
            beats: 0.0,
        };
        assert!((clock.beats(500) - 1.0).abs() < 1e-6);
        let stopped = ClockState {
            running: false,
            ..clock
        };
        assert_eq!(stopped.beats(500), 0.0);
    }
}
