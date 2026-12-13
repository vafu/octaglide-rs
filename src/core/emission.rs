//! Lane emission policy: how often a CV lane needs the wire.

/// Wire resolution for one lane update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// One 7-bit CC.
    SevenBit,
    /// A 14-bit pair (two CCs).
    HighRes,
}

impl Resolution {
    /// Allowed CV error for this resolution, as a fraction of full scale.
    pub const fn error(self) -> f32 {
        match self {
            Self::SevenBit => 1.0 / 128.0,
            Self::HighRes => 1.0 / 16384.0,
        }
    }

    /// Wire cost in MIDI messages.
    pub const fn cost(self) -> u32 {
        match self {
            Self::SevenBit => 1,
            Self::HighRes => 2,
        }
    }
}

/// One lane's predicted demand for the next tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneDemand {
    pub voice: crate::core::VoiceId,
    pub lane: u8,
    /// Larger wins when the budget is short.
    pub priority: u8,
    /// Minimum interval between updates, from the shape's maximum slope.
    pub interval_ms: u32,
    pub resolution: Resolution,
    /// Newest value for this lane.
    pub value: f32,
}

/// Bandwidth hint for a lane that just wants the current tick's value.
pub const INPUT_DRIVEN_INTERVAL_MS: u32 = 10;

/// Total lane-CV messages the wire budget allows per second.
pub const LANE_BUDGET_PER_SEC: u32 = 2_000;

/// Credits are kept in milli-messages so fractional ticks do not round away.
const CREDIT_UNIT: u32 = 1_000;
/// Never let an idle period accumulate a burst larger than this.
const CREDIT_CAP: u32 = 20 * CREDIT_UNIT;

/// Latest-value scheduler for lane CV.
///
/// Lanes offer their newest value; the scheduler emits at most the budget and
/// leaves the rest pending. Pending values are replaced, never queued.
pub struct LaneScheduler {
    pending: [Option<LaneDemand>; 16],
    last_ms: [u32; 16],
    credits: u32,
    now_ms: u32,
}

impl LaneScheduler {
    pub const fn new() -> Self {
        Self {
            pending: [None; 16],
            last_ms: [0; 16],
            credits: 0,
            now_ms: 0,
        }
    }

    fn slot(demand: &LaneDemand) -> usize {
        usize::from(demand.voice.0) * 4 + usize::from(demand.lane) % 4
    }

    pub fn offer(&mut self, demand: LaneDemand) {
        self.pending[Self::slot(&demand)] = Some(demand);
    }

    pub fn tick(&mut self, delta_ms: u32) {
        self.now_ms = self.now_ms.wrapping_add(delta_ms);
        let income = LANE_BUDGET_PER_SEC.saturating_mul(delta_ms);
        self.credits = self.credits.saturating_add(income).min(CREDIT_CAP);
    }

    /// Takes the best update that is due and affordable.
    pub fn next(&mut self) -> Option<LaneDemand> {
        let mut best: Option<(usize, u8, u32, bool)> = None;
        for (index, slot) in self.pending.iter().enumerate() {
            let Some(demand) = slot else { continue };
            let urgent = demand.value <= 0.0001;
            let age = self.now_ms.wrapping_sub(self.last_ms[index]);
            if !urgent && age < demand.interval_ms {
                continue;
            }
            let cost = demand.resolution.cost().saturating_mul(CREDIT_UNIT);
            if !urgent && self.credits < cost {
                continue;
            }
            let better = match best {
                None => true,
                Some((_, best_priority, best_age, best_urgent)) => {
                    if urgent != best_urgent {
                        urgent
                    } else if demand.priority != best_priority {
                        demand.priority > best_priority
                    } else {
                        age > best_age
                    }
                }
            };
            if better {
                best = Some((index, demand.priority, age, urgent));
            }
        }

        let (index, _, _, urgent) = best?;
        let demand = self.pending[index].take()?;
        let cost = demand.resolution.cost().saturating_mul(CREDIT_UNIT);
        self.credits = if urgent {
            self.credits.saturating_sub(cost)
        } else {
            self.credits.saturating_sub(cost)
        };
        self.last_ms[index] = self.now_ms;
        Some(demand)
    }
}

impl Default for LaneScheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::VoiceId;

    fn demand(voice: u8, lane: u8, priority: u8, interval: u32) -> LaneDemand {
        LaneDemand {
            voice: VoiceId(voice),
            lane,
            priority,
            interval_ms: interval,
            resolution: Resolution::SevenBit,
            value: 0.5,
        }
    }

    #[test]
    fn budget_caps_a_tick() {
        let mut s = LaneScheduler::new();
        for voice in 0..4 {
            for lane in 0..4 {
                s.offer(demand(voice, lane, 1, 0));
            }
        }
        s.tick(5); // 2000/s * 5 ms = 10 messages
        let mut sent = 0;
        while s.next().is_some() {
            sent += 1;
        }
        assert_eq!(sent, 10);
    }

    #[test]
    fn envelopes_win_over_lfos() {
        let mut s = LaneScheduler::new();
        s.offer(demand(0, 0, 1, 0));
        s.offer(demand(1, 0, 3, 0));
        s.tick(5);
        assert_eq!(s.next().unwrap().priority, 3);
    }

    #[test]
    fn interval_holds_a_lane_back() {
        let mut s = LaneScheduler::new();
        s.offer(demand(0, 0, 1, 20));
        s.tick(5);
        assert!(s.next().is_none());
        s.tick(20);
        assert!(s.next().is_some());
    }
}
