//! Musical time: tempo, transport, and the MIDI clock that derives it.

/// MIDI timing clocks per quarter note.
pub const MIDI_PPQN: u32 = 24;

/// Tempo used before any MIDI clock has been seen (and as the fallback).
pub const DEFAULT_BPM: f32 = 120.0;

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
}

impl ClockState {
    pub const DEFAULT: Self = Self {
        bpm: DEFAULT_BPM,
        running: true,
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

/// Where musical time comes from.
///
/// Consumers never call this directly; `Core` snapshots it into a
/// [`ClockState`] once per tick. An internal clock or an analog clock can
/// implement the same trait later, so sequencer modes can share it.
pub trait ClockSource {
    fn state(&self) -> ClockState;
}

/// MIDI 24-PPQN clock with a median tempo estimate.
#[derive(Debug)]
pub struct MidiClock {
    bpm: f32,
    running: bool,
    last_at_ms: Option<u32>,
    intervals: [u32; MIDI_PPQN as usize],
    head: usize,
    len: usize,
}

impl MidiClock {
    pub const fn new() -> Self {
        Self {
            bpm: DEFAULT_BPM,
            running: true,
            last_at_ms: None,
            intervals: [0; MIDI_PPQN as usize],
            head: 0,
            len: 0,
        }
    }

    pub fn bpm(&self) -> f32 {
        self.bpm
    }

    pub fn on_event(&mut self, kind: ClockKind, at_ms: u32) {
        match kind {
            ClockKind::Tick => {
                if let Some(last) = self.last_at_ms {
                    let interval = at_ms.wrapping_sub(last);
                    // Anything outside a sane range is a gap, not a tempo.
                    if (2..=2_000).contains(&interval) {
                        self.push_interval(interval);
                        self.estimate();
                    }
                }
                self.last_at_ms = if self.running { Some(at_ms) } else { None };
            }
            ClockKind::Start => {
                // Restart from scratch so a stale interval cannot skew tempo.
                self.running = true;
                self.last_at_ms = None;
                self.head = 0;
                self.len = 0;
            }
            ClockKind::Continue => {
                self.running = true;
                self.last_at_ms = None;
            }
            ClockKind::Stop => {
                self.running = false;
                self.last_at_ms = None;
            }
        }
    }

    fn push_interval(&mut self, interval: u32) {
        self.intervals[self.head] = interval;
        self.head = (self.head + 1) % self.intervals.len();
        if self.len < self.intervals.len() {
            self.len += 1;
        }
    }

    /// Median of the recent tick intervals, converted to BPM.
    fn estimate(&mut self) {
        if self.len == 0 {
            return;
        }
        let mut sorted = [0u32; MIDI_PPQN as usize];
        sorted[..self.len].copy_from_slice(&self.intervals[..self.len]);
        let slice = &mut sorted[..self.len];
        slice.sort_unstable();
        let median = slice[slice.len() / 2];
        if median > 0 {
            self.bpm = 60_000.0 / (median as f32 * MIDI_PPQN as f32);
        }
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_120_and_running() {
        let clock = MidiClock::new();
        assert_eq!(clock.bpm(), DEFAULT_BPM);
        assert!(clock.state().running);
    }

    #[test]
    fn estimates_120_bpm_from_24_ppqn() {
        let mut clock = MidiClock::new();
        // 21 ms per tick is 60000 / (21 * 24) = 119 BPM.
        for i in 0..48 {
            clock.on_event(ClockKind::Tick, i * 21);
        }
        assert!((clock.bpm() - 119.05).abs() < 1.0, "bpm {}", clock.bpm());
    }

    #[test]
    fn transport_gates_the_clock() {
        let mut clock = MidiClock::new();
        clock.on_event(ClockKind::Stop, 0);
        assert!(!clock.state().running);
        clock.on_event(ClockKind::Start, 10);
        assert!(clock.state().running);
        clock.on_event(ClockKind::Continue, 20);
        assert!(clock.state().running);
    }

    #[test]
    fn beats_are_tempo_relative() {
        let clock = ClockState {
            bpm: 120.0,
            running: true,
        };
        assert!((clock.beats(500) - 1.0).abs() < 1e-6);
        let stopped = ClockState {
            running: false,
            ..clock
        };
        assert_eq!(stopped.beats(500), 0.0);
    }
}
