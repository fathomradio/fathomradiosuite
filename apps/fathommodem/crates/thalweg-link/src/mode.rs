// SPDX-License-Identifier: GPL-2.0-or-later

//! The ladder of data modes and the rate adaptation rule.
//!
//! A mode is a PHY modulation, an LDPC code rate and codeword length,
//! and the number of codewords in each PHY frame. [`MODES`] lists them
//! from the most robust to the fastest, all on the 2300 Hz profile.
//! Control messages (handshake, acknowledgements, identification) always
//! use [`CONTROL`], the most robust format there is.
//!
//! The receiving station picks the mode for each burst and sends its
//! choice back in the acknowledgement, because it is the one that sees
//! the channel. [`next_mode`] makes the choice from two measurements of
//! the burst just received: the mean SNR the PHY reported for its frames
//! and the share of codewords that failed to decode. The SNR sets a
//! ceiling, from the thresholds in [`Mode::min_snr_db`]; the failure rate
//! moves the mode down quickly and up one step at a time.

use thalweg_fec::{BlockSize, LdpcCode, Rate};
use thalweg_phy::{tx, FrameHeader, FrameType, Modulation, Profile};

use crate::message::DATA_OVERHEAD;

/// One data mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    /// Frame type: ARQ data for the data modes, control for
    /// [`CONTROL`].
    pub frame_type: FrameType,
    /// Payload modulation.
    pub modulation: Modulation,
    /// LDPC code rate.
    pub rate: Rate,
    /// Codeword length.
    pub block_size: BlockSize,
    /// Codewords per PHY frame, interleaved together.
    pub blocks: u8,
    /// Least SNR, as the PHY reports it per payload carrier, at which
    /// the mode is worth trying, in dB.
    pub min_snr_db: f32,
}

/// Longest data burst, in milliseconds. A burst stops short of this.
pub const BURST_TARGET_MS: u64 = 8000;
/// Most frames in one burst. The frame index has three bits.
pub const MAX_BURST_FRAMES: usize = 8;
/// Most codewords in one burst. The acknowledgement has a 64-bit map.
pub const MAX_BURST_SLOTS: usize = 64;

/// SNR margin kept above a mode's threshold before moving up to it, in
/// dB.
pub const UP_MARGIN_DB: f32 = 1.0;

/// The data modes, most robust first.
///
/// The SNR thresholds come from the `link_thresholds` example in
/// thalweg-rt: for each mode, the lowest reported SNR from which fewer
/// than 10 % of codewords fail, over AWGN and the good, moderate and
/// poor fading channels together. The first mode is the floor and has
/// no threshold.
pub const MODES: [Mode; 10] = [
    mode(
        Modulation::Bpsk,
        Rate::R1_2,
        BlockSize::Medium,
        2,
        f32::NEG_INFINITY,
    ),
    mode(Modulation::Qpsk, Rate::R1_2, BlockSize::Long, 2, 5.0),
    mode(Modulation::Qpsk, Rate::R2_3, BlockSize::Long, 2, 8.0),
    mode(Modulation::Qpsk, Rate::R3_4, BlockSize::Long, 3, 10.0),
    mode(Modulation::Qam16, Rate::R1_2, BlockSize::Long, 4, 12.0),
    mode(Modulation::Qam16, Rate::R2_3, BlockSize::Long, 4, 14.0),
    mode(Modulation::Qam16, Rate::R3_4, BlockSize::Long, 4, 16.0),
    mode(Modulation::Qam64, Rate::R2_3, BlockSize::Long, 6, 20.0),
    mode(Modulation::Qam64, Rate::R3_4, BlockSize::Long, 6, 22.0),
    mode(Modulation::Qam64, Rate::R5_6, BlockSize::Long, 6, 24.0),
];

/// Format of control frames: BPSK, rate 1/2, short codewords.
pub const CONTROL: Mode = Mode {
    frame_type: FrameType::Control,
    ..mode(
        Modulation::Bpsk,
        Rate::R1_2,
        BlockSize::Short,
        1,
        f32::NEG_INFINITY,
    )
};

/// Index of the fastest mode.
pub const TOP_MODE: u8 = MODES.len() as u8 - 1;

const fn mode(
    modulation: Modulation,
    rate: Rate,
    block_size: BlockSize,
    blocks: u8,
    min_snr_db: f32,
) -> Mode {
    Mode {
        frame_type: FrameType::ArqData,
        modulation,
        rate,
        block_size,
        blocks,
        min_snr_db,
    }
}

/// An LDPC code: rate and codeword length.
pub type CodeId = (Rate, BlockSize);

impl Mode {
    /// The mode at `index`, clamped to the ladder.
    #[must_use]
    pub fn get(index: u8) -> &'static Mode {
        &MODES[usize::from(index.min(TOP_MODE))]
    }

    /// The LDPC code.
    #[must_use]
    pub fn code(&self) -> CodeId {
        (self.rate, self.block_size)
    }

    /// Information bytes per codeword.
    #[must_use]
    pub fn info_bytes(&self) -> usize {
        // Every code's information length is a whole number of bytes.
        let (num, den) = self.rate.fraction();
        self.block_size.codeword_bits() * num as usize / den as usize / 8
    }

    /// File bytes per data codeword.
    #[must_use]
    pub fn data_capacity(&self) -> usize {
        self.info_bytes() - DATA_OVERHEAD
    }

    /// Frame header of frame `sequence` in this mode.
    #[must_use]
    pub fn header(&self, profile: &Profile, sequence: u8) -> FrameHeader {
        FrameHeader {
            frame_type: self.frame_type,
            profile: profile.id,
            modulation: self.modulation,
            rate: Some(self.rate),
            block_size: self.block_size,
            blocks: self.blocks,
            sequence,
            redundancy: 0,
        }
    }

    /// Air time of one frame, in milliseconds, rounded up.
    #[must_use]
    pub fn frame_ms(&self, profile: &Profile) -> u64 {
        let samples = tx::frame_len(profile, &self.header(profile, 0)) as u64;
        (samples * 1000).div_ceil(u64::from(thalweg_phy::AUDIO_RATE))
    }

    /// Frames in a full burst.
    #[must_use]
    pub fn burst_frames(&self, profile: &Profile) -> usize {
        let by_time = (BURST_TARGET_MS / self.frame_ms(profile)) as usize;
        let by_slots = MAX_BURST_SLOTS / usize::from(self.blocks);
        by_time.min(by_slots).clamp(1, MAX_BURST_FRAMES)
    }

    /// Information bits per second while a full burst is on the air,
    /// before message overhead.
    #[must_use]
    pub fn info_rate_bps(&self, profile: &Profile) -> f64 {
        let bits = (self.info_bytes() * 8 * usize::from(self.blocks)) as f64;
        bits * 1000.0 / self.frame_ms(profile) as f64
    }

    /// Whether `header` is a frame of this mode.
    #[must_use]
    pub fn matches(&self, header: &FrameHeader) -> bool {
        header.frame_type == self.frame_type
            && header.redundancy == 0
            && header.modulation == self.modulation
            && header.rate == Some(self.rate)
            && header.block_size == self.block_size
            && header.blocks == self.blocks
    }
}

/// Builds an [`LdpcCode`] for a code id.
#[must_use]
pub fn ldpc(code: CodeId) -> LdpcCode {
    LdpcCode::new(code.0, code.1)
}

/// What the receiver saw of one data burst.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BurstQuality {
    /// Mean SNR the PHY reported over the burst's frames, in dB, or
    /// `None` if no frame was heard.
    pub snr_db: Option<f32>,
    /// Codewords the burst held, as far as the receiver can tell.
    pub slots: usize,
    /// Codewords that are still not decoded.
    pub failed: usize,
}

/// The mode for the next burst, after a burst in `current` with
/// `quality`, never above `ceiling`.
///
/// - More than half the codewords failed: drop at least one step.
/// - More than a fifth failed: stay, or drop.
/// - Otherwise: move up at most one step.
///
/// In every case the mode is no faster than the fastest one whose SNR
/// threshold, plus [`UP_MARGIN_DB`] when moving up, is below the
/// measured SNR. With no frame heard, the mode drops one step.
#[must_use]
pub fn next_mode(current: u8, quality: &BurstQuality, ceiling: u8) -> u8 {
    let current = current.min(TOP_MODE);
    let ceiling = ceiling.min(TOP_MODE);
    let Some(snr) = quality.snr_db else {
        return current.saturating_sub(1).min(ceiling);
    };
    let by_snr = snr_ceiling(snr, current);
    let failed = quality.failed as f32 / quality.slots.max(1) as f32;
    let by_errors = if failed > 0.5 {
        current.saturating_sub(1)
    } else if failed > 0.2 {
        current
    } else {
        current.saturating_add(1)
    };
    by_snr.min(by_errors).min(ceiling)
}

/// Fastest mode the SNR supports. A mode above `current` needs the
/// margin as well.
#[must_use]
pub fn snr_ceiling(snr_db: f32, current: u8) -> u8 {
    let mut best = 0;
    for (i, m) in MODES.iter().enumerate() {
        let margin = if i > usize::from(current) {
            UP_MARGIN_DB
        } else {
            0.0
        };
        if snr_db >= m.min_snr_db + margin {
            best = i as u8;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::{next_mode, snr_ceiling, BurstQuality, Mode, CONTROL, MODES, TOP_MODE};
    use thalweg_phy::{Profile, MAX_OCCUPIED_BANDWIDTH_HZ};

    #[test]
    fn the_ladder_gets_faster_and_fits_the_limits() {
        let p = Profile::WIDE_2300;
        assert!(p.occupied_bandwidth_hz() <= MAX_OCCUPIED_BANDWIDTH_HZ as f32);
        let mut last = 0.0;
        for m in &MODES {
            let rate = m.info_rate_bps(&p);
            assert!(rate > last, "{m:?}");
            last = rate;
            let frames = m.burst_frames(&p);
            assert!(frames * usize::from(m.blocks) <= super::MAX_BURST_SLOTS);
            assert!(frames as u64 * m.frame_ms(&p) <= super::BURST_TARGET_MS + m.frame_ms(&p));
            assert!(m.data_capacity() > 80);
            assert!(m.info_bytes() <= 255 + super::DATA_OVERHEAD);
        }
        assert!(MODES.windows(2).all(|w| w[0].min_snr_db < w[1].min_snr_db));
        // Control frames are distinguished by their short codewords.
        assert!(MODES.iter().all(|m| m.block_size != CONTROL.block_size));
        assert_eq!(CONTROL.info_bytes(), 48);
    }

    #[test]
    fn errors_move_down_fast_and_up_slowly() {
        let q = |snr, failed| BurstQuality {
            snr_db: Some(snr),
            slots: 20,
            failed,
        };
        assert_eq!(next_mode(5, &q(40.0, 0), TOP_MODE), 6);
        assert_eq!(next_mode(5, &q(40.0, 5), TOP_MODE), 5);
        assert_eq!(next_mode(5, &q(40.0, 15), TOP_MODE), 4);
        assert_eq!(next_mode(5, &q(40.0, 0), 5), 5);
        // A low SNR pulls the mode straight down.
        assert_eq!(next_mode(8, &q(6.0, 0), TOP_MODE), 1);
        assert_eq!(next_mode(0, &q(-5.0, 20), TOP_MODE), 0);
        let silent = BurstQuality {
            snr_db: None,
            slots: 0,
            failed: 0,
        };
        assert_eq!(next_mode(3, &silent, TOP_MODE), 2);
        assert_eq!(next_mode(0, &silent, TOP_MODE), 0);
    }

    #[test]
    fn moving_up_needs_the_margin() {
        let m = Mode::get(4).min_snr_db;
        assert_eq!(snr_ceiling(m + 0.5, 3), 3);
        assert_eq!(snr_ceiling(m + 0.5, 4), 4);
        assert_eq!(snr_ceiling(m + 1.5, 3), 4);
    }
}
