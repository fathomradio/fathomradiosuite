// SPDX-License-Identifier: GPL-2.0-or-later

//! The ladder of data modes and the rate adaptation rule.
//!
//! A mode is a PHY profile and modulation, an LDPC code rate and
//! codeword length, and the number of codewords in each PHY frame.
//! [`MODES`] lists them from the most robust to the fastest. The first
//! two use the robust low-SNR profile, which sends three increments of
//! extra parity with every codeword; the rest use the 2300 Hz profile.
//!
//! Control messages (handshake, acknowledgements, identification) use
//! [`CONTROL`], on the robust profile, unless the link is good enough
//! for [`FAST_CONTROL`] (see [`FAST_CONTROL_MIN_SNR_DB`]). The handshake
//! and the disconnect always use [`CONTROL`].
//!
//! The receiving station picks the mode for each burst and sends its
//! choice back in the acknowledgement, because it is the one that sees
//! the channel. [`next_mode`] makes the choice from two measurements of
//! the burst just received: the mean SNR the PHY reported for its frames
//! and the share of codewords that failed to decode. The SNR sets a
//! ceiling, from the thresholds in [`Mode::min_snr_db`]; the failure rate
//! moves the mode down quickly and up one step at a time.
//!
//! The thresholds hold on fading channels, so on a steady channel a
//! faster mode often works below its threshold. [`RateControl`] finds
//! out by probing: after clean bursts at the SNR ceiling it tries one
//! mode up, and when that works it keeps the difference as an SNR
//! bonus for this direction of the session. A probe that fails, or a
//! failure in a mode only the bonus allowed, takes the bonus back down
//! and makes the next probe wait longer.

use fathommodem_fec::{BlockSize, LdpcCode, Rate};
use fathommodem_phy::{tx, FrameHeader, FrameType, Modulation, ProfileId};

use crate::message::DATA_OVERHEAD;

/// One data mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    /// Frame type: ARQ data for the data modes, control for
    /// [`CONTROL`] and [`FAST_CONTROL`].
    pub frame_type: FrameType,
    /// PHY profile.
    pub profile: ProfileId,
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

/// Clean bursts at the SNR ceiling before the first probe.
pub const PROBE_WAIT: u32 = 2;
/// Most clean bursts between probes, after probes have failed.
pub const MAX_PROBE_WAIT: u32 = 16;
/// Largest SNR bonus probing can earn, in dB.
pub const MAX_BONUS_DB: f32 = 12.0;
/// Share of a probe burst's codewords that may fail for the probe to
/// count as a success. The thresholds in [`MODES`] use the same share.
pub const PROBE_MAX_FAILED: f32 = 0.1;

/// The data modes, most robust first.
///
/// The first two are on the robust profile, whose codewords carry
/// three increments of extra parity, so their code rate is a quarter of
/// the rate named. The SNR thresholds come from the `link_thresholds`
/// example in fathommodem-rt, over AWGN and the good, moderate and poor
/// fading channels together: for each mode, the lowest reported SNR
/// from which fewer than 10 % of codewords fail. Modes 1 and 2 instead
/// start where their expected goodput passes that of the mode below,
/// since there a few failed codewords, sent again and soft-combined,
/// cost less than halving the rate. The first mode is the floor and
/// has no threshold.
pub const MODES: [Mode; 12] = [
    Mode {
        profile: ProfileId::Robust2300,
        ..mode(
            Modulation::Bpsk,
            Rate::R1_2,
            BlockSize::Medium,
            1,
            f32::NEG_INFINITY,
        )
    },
    Mode {
        profile: ProfileId::Robust2300,
        ..mode(Modulation::Qpsk, Rate::R1_2, BlockSize::Medium, 2, -2.0)
    },
    mode(Modulation::Bpsk, Rate::R1_2, BlockSize::Medium, 2, 1.0),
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

/// Format of control frames on the robust profile: BPSK, rate 1/2
/// short codewords with three increments of extra parity, one message
/// per codeword.
pub const CONTROL: Mode = Mode {
    frame_type: FrameType::Control,
    profile: ProfileId::Robust2300,
    ..mode(
        Modulation::Bpsk,
        Rate::R1_2,
        BlockSize::Short,
        1,
        f32::NEG_INFINITY,
    )
};

/// Format of control frames on a good link: the 2300 Hz profile, BPSK,
/// rate 1/2 short codewords, each message twice (see
/// [`Mode::copies`]). They take about half the air time of [`CONTROL`].
pub const FAST_CONTROL: Mode = Mode {
    frame_type: FrameType::Control,
    ..mode(
        Modulation::Bpsk,
        Rate::R1_2,
        BlockSize::Short,
        1,
        f32::NEG_INFINITY,
    )
};

/// Least SNR, as the PHY reports it, of the last frame heard from the
/// other station, at which a connected station sends acknowledgements,
/// turn, break and identification messages in [`FAST_CONTROL`].
pub const FAST_CONTROL_MIN_SNR_DB: f32 = 8.0;

/// Least SNR, as the PHY reports it, of the last frame heard, at which
/// a station sends in [`FAST_CONTROL`] once its last
/// [`FAST_CONTROL_CLEAN_BURSTS`] data bursts each decoded in full the
/// first time. A steady channel lets the shorter format through well
/// below [`FAST_CONTROL_MIN_SNR_DB`]; a fading one seldom gives clean
/// bursts in a row at this SNR.
pub const FAST_CONTROL_CLEAN_SNR_DB: f32 = 2.0;

/// Clean data bursts in a row before [`FAST_CONTROL_CLEAN_SNR_DB`]
/// applies.
pub const FAST_CONTROL_CLEAN_BURSTS: u32 = 2;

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
        profile: ProfileId::Wide2300,
        modulation,
        rate,
        block_size,
        blocks,
        min_snr_db,
    }
}

/// An LDPC code: rate, codeword length, and increments of extra parity
/// sent with each codeword.
pub type CodeId = (Rate, BlockSize, usize);

impl Mode {
    /// The mode at `index`, clamped to the ladder.
    #[must_use]
    pub fn get(index: u8) -> &'static Mode {
        &MODES[usize::from(index.min(TOP_MODE))]
    }

    /// The LDPC code, with the extra parity the profile sends.
    #[must_use]
    pub fn code(&self) -> CodeId {
        (
            self.rate,
            self.block_size,
            self.profile.profile().extra_parity,
        )
    }

    /// Copies of each message in a control frame of this format. The
    /// receiver adds up their soft values before decoding. Formats with
    /// extra parity send each message once.
    #[must_use]
    pub fn copies(&self) -> usize {
        if self.profile.profile().extra_parity > 0 {
            1
        } else {
            2
        }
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
    pub fn header(&self, sequence: u8) -> FrameHeader {
        FrameHeader {
            version: fathommodem_phy::VERSION,
            frame_type: self.frame_type,
            profile: self.profile,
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
    pub fn frame_ms(&self) -> u64 {
        let samples = tx::frame_len(&self.header(0)) as u64;
        (samples * 1000).div_ceil(u64::from(fathommodem_phy::AUDIO_RATE))
    }

    /// Frames in a full burst.
    #[must_use]
    pub fn burst_frames(&self) -> usize {
        let by_time = (BURST_TARGET_MS / self.frame_ms()) as usize;
        let by_slots = MAX_BURST_SLOTS / usize::from(self.blocks);
        by_time.min(by_slots).clamp(1, MAX_BURST_FRAMES)
    }

    /// Information bits per second while a full burst is on the air,
    /// before message overhead.
    #[must_use]
    pub fn info_rate_bps(&self) -> f64 {
        let bits = (self.info_bytes() * 8 * usize::from(self.blocks)) as f64;
        bits * 1000.0 / self.frame_ms() as f64
    }

    /// Whether `header` is a frame of this mode.
    #[must_use]
    pub fn matches(&self, header: &FrameHeader) -> bool {
        header.frame_type == self.frame_type
            && header.profile == self.profile
            && header.redundancy == 0
            && header.modulation == self.modulation
            && header.rate == Some(self.rate)
            && header.block_size == self.block_size
            && header.blocks == self.blocks
    }
}

/// Builds an [`LdpcCode`] for a code id.
///
/// # Panics
///
/// Panics if the code id asks for more increments than there are.
#[must_use]
pub fn ldpc(code: CodeId) -> LdpcCode {
    LdpcCode::with_increments(code.0, code.1, code.2).expect("increments")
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

/// Rate adaptation with probing, for one direction of a session. The
/// receiving station keeps it.
///
/// [`RateControl::next`] starts from [`next_mode`], with the measured
/// SNR raised by the bonus earned so far. When a burst decodes in full
/// at the SNR ceiling, and enough such bursts have come in a row, it
/// asks for the mode one step up instead: a probe. If the probe burst
/// decodes with at most [`PROBE_MAX_FAILED`] of its codewords failing,
/// the bonus grows to what that mode needed at the SNR measured, so the
/// session stays there and may probe again. If it fails, the next
/// probe waits twice as many clean bursts, up to [`MAX_PROBE_WAIT`].
/// A mode above the plain SNR ceiling that loses more than a fifth of
/// its codewords lowers the bonus until that mode is out of reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RateControl {
    bonus_db: f32,
    clean: u32,
    wait: u32,
    probe: Option<u8>,
}

impl Default for RateControl {
    fn default() -> Self {
        Self::new()
    }
}

impl RateControl {
    /// No bonus, and the first probe after [`PROBE_WAIT`] clean bursts.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bonus_db: 0.0,
            clean: 0,
            wait: PROBE_WAIT,
            probe: None,
        }
    }

    /// SNR bonus earned by probing, in dB.
    #[must_use]
    pub fn bonus_db(&self) -> f32 {
        self.bonus_db
    }

    /// Mode being probed, if the last choice was a probe.
    #[must_use]
    pub fn probing(&self) -> Option<u8> {
        self.probe
    }

    /// Fastest mode for a first burst at `snr_db`, with the bonus.
    #[must_use]
    pub fn first_mode(&self, snr_db: f32) -> u8 {
        snr_ceiling(snr_db + self.bonus_db, 0)
    }

    /// The mode for the next burst, after a burst in `current` with
    /// `quality`, never above `ceiling`.
    pub fn next(&mut self, current: u8, quality: &BurstQuality, ceiling: u8) -> u8 {
        let current = current.min(TOP_MODE);
        let ceiling = ceiling.min(TOP_MODE);
        let probed = self.probe.take() == Some(current);
        let Some(snr) = quality.snr_db else {
            self.clean = 0;
            if probed {
                self.back_off();
            }
            return next_mode(current, quality, ceiling);
        };
        let failed = quality.failed as f32 / quality.slots.max(1) as f32;
        let threshold = Mode::get(current).min_snr_db;
        if probed {
            if failed <= PROBE_MAX_FAILED {
                self.bonus_db = self.bonus_db.max(threshold - snr).min(MAX_BONUS_DB);
                self.wait = PROBE_WAIT;
            } else {
                self.back_off();
            }
        } else if failed > 0.2 && snr_ceiling(snr, current) < current && self.bonus_db > 0.0 {
            // The bonus allowed this mode and it failed: take enough
            // back that it no longer does.
            self.bonus_db = (threshold - snr - 0.5).clamp(0.0, self.bonus_db);
            self.back_off();
        }
        let boosted = BurstQuality {
            snr_db: Some(snr + self.bonus_db),
            ..*quality
        };
        let by_snr = snr_ceiling(snr + self.bonus_db, current);
        let next = next_mode(current, &boosted, ceiling);
        if quality.failed == 0 && next == current && by_snr == current && current < ceiling {
            self.clean += 1;
            if self.clean >= self.wait {
                self.clean = 0;
                self.probe = Some(current + 1);
                return current + 1;
            }
        } else if quality.failed > 0 || next < current {
            self.clean = 0;
        }
        next
    }

    fn back_off(&mut self) {
        self.clean = 0;
        self.wait = (self.wait * 2).min(MAX_PROBE_WAIT);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        next_mode, snr_ceiling, BurstQuality, Mode, RateControl, CONTROL, MODES, PROBE_WAIT,
        TOP_MODE,
    };
    use fathommodem_phy::{Profile, MAX_OCCUPIED_BANDWIDTH_HZ};

    #[test]
    fn the_ladder_gets_faster_and_fits_the_limits() {
        let p = Profile::WIDE_2300;
        assert!(p.occupied_bandwidth_hz() <= MAX_OCCUPIED_BANDWIDTH_HZ as f32);
        let mut last = 0.0;
        for m in &MODES {
            let rate = m.info_rate_bps();
            assert!(rate > last, "{m:?}");
            last = rate;
            let frames = m.burst_frames();
            assert!(frames * usize::from(m.blocks) <= super::MAX_BURST_SLOTS);
            assert!(frames as u64 * m.frame_ms() <= super::BURST_TARGET_MS + m.frame_ms());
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
        assert_eq!(next_mode(8, &q(6.0, 0), TOP_MODE), 3);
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

    fn burst(snr: f32, slots: usize, failed: usize) -> BurstQuality {
        BurstQuality {
            snr_db: Some(snr),
            slots,
            failed,
        }
    }

    #[test]
    fn clean_bursts_at_the_ceiling_probe_one_mode_up() {
        let mut rc = RateControl::new();
        // Mode 3 is the ceiling at 6 dB.
        assert_eq!(snr_ceiling(6.0, 3), 3);
        for _ in 1..PROBE_WAIT {
            assert_eq!(rc.next(3, &burst(6.0, 8, 0), TOP_MODE), 3);
            assert_eq!(rc.probing(), None);
        }
        assert_eq!(rc.next(3, &burst(6.0, 8, 0), TOP_MODE), 4);
        assert_eq!(rc.probing(), Some(4));
        // The probe works: the bonus keeps mode 4 at this SNR.
        assert_eq!(rc.next(4, &burst(6.0, 8, 0), TOP_MODE), 4);
        assert!((rc.bonus_db() - (Mode::get(4).min_snr_db - 6.0)).abs() < 1e-6);
        // A first burst after a turn still keeps the margin.
        assert_eq!(rc.first_mode(6.0), 3);
        assert_eq!(rc.first_mode(6.0 + super::UP_MARGIN_DB), 4);
        // And it keeps climbing on a clean channel.
        let mut mode = 4;
        for _ in 0..20 {
            mode = rc.next(mode, &burst(6.0, 8, 0), TOP_MODE);
        }
        assert!(mode > 5, "{mode}");
        assert!(rc.bonus_db() <= super::MAX_BONUS_DB);
    }

    #[test]
    fn failed_probes_wait_longer() {
        let mut rc = RateControl::new();
        let mut probes = Vec::new();
        let mut mode = 3;
        for i in 0..60 {
            let failed = if rc.probing().is_some() { 6 } else { 0 };
            mode = rc.next(mode, &burst(6.0, 8, failed), TOP_MODE);
            if rc.probing().is_some() {
                probes.push(i);
            }
            assert!(mode <= 4);
        }
        assert_eq!(rc.bonus_db(), 0.0);
        let gaps: Vec<_> = probes.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(gaps.windows(2).all(|w| w[1] >= w[0]), "{gaps:?}");
        assert!(*gaps.last().unwrap() >= super::MAX_PROBE_WAIT as usize);
    }

    #[test]
    fn failures_take_the_bonus_back() {
        let mut rc = RateControl::new();
        let mut mode = 3;
        for _ in 0..12 {
            mode = rc.next(mode, &burst(6.0, 8, 0), TOP_MODE);
        }
        while rc.probing().is_some() {
            mode = rc.next(mode, &burst(6.0, 8, 0), TOP_MODE);
        }
        assert!(mode >= 5);
        let bonus = rc.bonus_db();
        // The channel starts fading: the mode the bonus allowed fails.
        let next = rc.next(mode, &burst(6.0, 8, 5), TOP_MODE);
        assert!(next < mode);
        assert!(rc.bonus_db() < bonus);
        assert!(rc.first_mode(6.0) < mode);
        // Without a bonus, nothing changes from the plain rule.
        let mut plain = RateControl::new();
        assert_eq!(plain.next(5, &burst(40.0, 20, 5), TOP_MODE), 5);
        assert_eq!(plain.next(5, &burst(40.0, 20, 15), TOP_MODE), 4);
        assert_eq!(plain.next(8, &burst(6.0, 20, 0), TOP_MODE), 3);
        // A probe never passes the ceiling.
        let mut capped = RateControl::new();
        for _ in 0..10 {
            assert_eq!(capped.next(3, &burst(6.0, 8, 0), 3), 3);
        }
    }
}
