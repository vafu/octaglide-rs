//! How the UI groups a voice's 16 consumers into labelled sections.
//!
//! Core addresses slots flat and opaque; sections exist only so the display
//! can label a group and so gestures can move between groups. The slot mapping
//! lives in [`super::selection`].

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Sequencing,
    Voicing,
    Modulation,
    Reserved,
}

impl Section {
    pub const COUNT: u8 = 4;

    pub const ALL: [Section; 4] = [
        Section::Sequencing,
        Section::Voicing,
        Section::Modulation,
        Section::Reserved,
    ];

    pub const fn index(self) -> u8 {
        match self {
            Self::Sequencing => 0,
            Self::Voicing => 1,
            Self::Modulation => 2,
            Self::Reserved => 3,
        }
    }

    pub const fn from_index(index: u8) -> Self {
        match index {
            0 => Self::Sequencing,
            1 => Self::Voicing,
            2 => Self::Modulation,
            _ => Self::Reserved,
        }
    }

    pub const fn next(self) -> Self {
        Self::from_index((self.index() + 1) % Self::COUNT)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sequencing => "SEQ",
            Self::Voicing => "VOI",
            Self::Modulation => "MOD",
            Self::Reserved => "RSV",
        }
    }
}
