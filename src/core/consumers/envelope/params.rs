//! Envelope parameters owned by the envelope consumer.

use crate::core::Trigger;

use super::{EnvelopeControl, to_u8};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvelopeStageParams {
    pub duration: u8,
    pub curve: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvelopeMode {
    Ad,
    Ar,
    Adsr,
}

impl EnvelopeMode {
    pub const COUNT: u8 = 3;

    pub const fn index(self) -> u8 {
        match self {
            Self::Ad => 0,
            Self::Ar => 1,
            Self::Adsr => 2,
        }
    }

    pub const fn from_index(index: u8) -> Self {
        match index {
            1 => Self::Ar,
            2 => Self::Adsr,
            _ => Self::Ad,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvelopeParams {
    pub attack: EnvelopeStageParams,
    pub decay: EnvelopeStageParams,
    pub release: EnvelopeStageParams,
    pub sustain: u8,
    pub mode: EnvelopeMode,
    pub trigger: Trigger,
}

impl EnvelopeParams {
    /// Applies a physical control address, if the envelope declares it.
    pub fn apply_control(&mut self, slot: u8, value: f32) {
        let Some(control) = EnvelopeControl::for_slot(slot) else {
            return;
        };
        let value = to_u8(value);
        match control {
            EnvelopeControl::AttackDuration => self.attack.duration = value,
            EnvelopeControl::DecayDuration => self.decay.duration = value,
            EnvelopeControl::Sustain => self.sustain = value,
            EnvelopeControl::ReleaseDuration => self.release.duration = value,
            EnvelopeControl::AttackCurve => self.attack.curve = value,
            EnvelopeControl::DecayCurve => self.decay.curve = value,
            EnvelopeControl::ReleaseCurve => self.release.curve = value,
        }
    }

    pub const INITIAL: Self = Self {
        attack: EnvelopeStageParams {
            duration: 20,
            curve: 64,
        },
        decay: EnvelopeStageParams {
            duration: 20,
            curve: 64,
        },
        release: EnvelopeStageParams {
            duration: 20,
            curve: 64,
        },
        sustain: 80,
        mode: EnvelopeMode::Ad,
        trigger: Trigger::NOTE_ONCE,
    };
}
