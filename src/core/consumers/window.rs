//! Mapping a normalized level into a bottom/top window.

/// A level range: `bottom` plus a `span`, both normalized controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelWindow {
    pub bottom: u8,
    pub span: u8,
}

impl LevelWindow {
    pub const INITIAL: Self = Self {
        bottom: 0,
        span: 127,
    };

    /// Maps `level` in 0..=1 into `bottom ..= bottom+span`, clamped to 0..=1.
    pub fn apply(&self, level: f32) -> f32 {
        let bottom = self.bottom as f32 / 127.0;
        let span = self.span as f32 / 127.0;
        (bottom + span * level.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    }
}
