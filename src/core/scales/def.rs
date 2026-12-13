//! Scale definitions and fixed-capacity names.

pub const MAX_NAME: usize = 20;
pub const MAX_DEGREES: usize = 31;

/// A short ASCII name stored inline.
///
/// Names can come from the SD card, so they cannot be `&'static str`. The
/// display snapshot is `Copy` and crosses an RTIC signal, so the name is
/// stored by value rather than by reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedName<const N: usize> {
    bytes: [u8; N],
    len: u8,
}

impl<const N: usize> FixedName<N> {
    pub const EMPTY: Self = Self {
        bytes: [0; N],
        len: 0,
    };

    /// Builds a name, truncating to `N` bytes.
    pub const fn new(name: &str) -> Self {
        let src = name.as_bytes();
        let len = if src.len() > N { N } else { src.len() };
        let mut bytes = [0u8; N];
        let mut i = 0;
        while i < len {
            bytes[i] = src[i];
            i += 1;
        }
        Self {
            bytes,
            len: len as u8,
        }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

impl<const N: usize> core::fmt::Display for FixedName<N> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One pitch set, in cents relative to its own tonic.
///
/// Built-in scales are heptatonic and octave-based, but the type makes no such
/// assumption: degrees are cents within an arbitrary period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaleDef {
    pub name: FixedName<MAX_NAME>,
    pub short: FixedName<MAX_NAME>,
    pub period_cents: u16,
    degrees: [u16; MAX_DEGREES],
    len: u8,
}

impl ScaleDef {
    pub const EMPTY: Self = Self {
        name: FixedName::EMPTY,
        short: FixedName::EMPTY,
        period_cents: 1200,
        degrees: [0; MAX_DEGREES],
        len: 1,
    };

    /// Rotates `parent` so that `mode` becomes the tonic.
    ///
    /// `parent` is ascending and starts at 0; the rotation keeps the result
    /// ascending within one period.
    pub const fn from_mode(
        parent: &[u16],
        period_cents: u16,
        name: &str,
        short: &str,
        mode: usize,
    ) -> Self {
        let n = parent.len();
        let len = if n == 0 || n > MAX_DEGREES { 0 } else { n };
        let mut degrees = [0u16; MAX_DEGREES];
        if len > 0 && period_cents > 0 {
            let base = parent[mode % n];
            let mut i = 0;
            while i < len {
                let raw = parent[(mode + i) % n];
                degrees[i] = (raw + period_cents - base) % period_cents;
                i += 1;
            }
        }
        Self {
            name: FixedName::new(name),
            short: FixedName::new(short),
            period_cents,
            degrees,
            len: len as u8,
        }
    }

    pub const fn len(&self) -> u8 {
        self.len
    }

    pub fn degree(&self, index: u8) -> Option<u16> {
        if index < self.len {
            Some(self.degrees[index as usize])
        } else {
            None
        }
    }
}
