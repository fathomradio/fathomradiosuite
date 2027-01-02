//! The 75 bits of a frame.

/// Bit of `flags`: the first frame of a message.
pub const FIRST: u8 = 1;
/// Bit of `flags`: the last frame of a message.
pub const LAST: u8 = 2;
/// Bit of `flags`: nothing but compressed text. Not sent in the normal speed.
pub const DATA: u8 = 4;

/// One frame: 72 bits and three flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Frame {
    /// The first bit sent is the highest of the 72.
    pub bits: u128,
    pub flags: u8,
}

impl Frame {
    #[must_use]
    pub fn new(bits: u128, flags: u8) -> Self {
        Self {
            bits: bits & ((1 << 72) - 1),
            flags: flags & 7,
        }
    }

    /// All 75 bits, the flags last.
    #[must_use]
    pub fn whole(self) -> u128 {
        self.bits << 3 | u128::from(self.flags)
    }

    #[must_use]
    pub fn of_whole(bits: u128) -> Self {
        Self::new(bits >> 3, (bits & 7) as u8)
    }

    #[must_use]
    pub fn is_first(self) -> bool {
        self.flags & FIRST != 0
    }

    #[must_use]
    pub fn is_last(self) -> bool {
        self.flags & LAST != 0
    }

    #[must_use]
    pub fn is_data(self) -> bool {
        self.flags & DATA != 0
    }
}
