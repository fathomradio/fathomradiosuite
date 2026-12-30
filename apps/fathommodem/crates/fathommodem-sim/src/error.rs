// SPDX-License-Identifier: GPL-2.0-or-later

//! Errors for the channel models and the measurement harness.

use std::fmt;

use crate::awgn::ChannelError;

/// Why a simulator part could not be built or run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimError {
    /// The master seed was zero.
    BadSeed,
    /// The sample rate is outside the supported range.
    BadSampleRate,
    /// The SNR or the noise reference bandwidth is not usable.
    BadSnr,
    /// The signal power is not finite and positive.
    BadSignalPower,
    /// The fading path delay is negative, too long, or not finite.
    BadDelay,
    /// The fading spread is outside the supported range.
    BadSpread,
    /// The frequency offset or drift is not finite.
    BadOffset,
    /// The sample clock offset is not finite or too large.
    BadClock,
    /// An interferer frequency is outside (0, sample_rate / 2).
    BadInterfererFrequency,
    /// An interferer level is not finite.
    BadInterfererLevel,
    /// A keyed interferer's element length is not finite and positive.
    BadKeying,
    /// The trial needs at least one bit and a non-zero frame length.
    BadTrial,
    /// The modem's sample rate differs from the channel's.
    SampleRateMismatch,
}

impl From<ChannelError> for SimError {
    fn from(error: ChannelError) -> Self {
        match error {
            ChannelError::BadSeed => Self::BadSeed,
            ChannelError::BadSnr => Self::BadSnr,
            ChannelError::BadSignalPower => Self::BadSignalPower,
        }
    }
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::BadSeed => "the seed must be non-zero",
            Self::BadSampleRate => "the sample rate must be between 8000 and 192000 Hz",
            Self::BadSnr => "the SNR and noise bandwidth must be finite, and the bandwidth positive and at most half the sample rate",
            Self::BadSignalPower => "the signal power must be finite and positive",
            Self::BadDelay => "the path delay must be between 0 and 20 ms",
            Self::BadSpread => "the frequency spread must be between 0.01 and 50 Hz",
            Self::BadOffset => "the frequency offset and drift must be finite",
            Self::BadClock => "the sample clock offset must be finite and at most 2000 ppm",
            Self::BadInterfererFrequency => {
                "an interferer frequency must be above 0 Hz and below half the sample rate"
            }
            Self::BadInterfererLevel => "an interferer level must be a finite number of dB",
            Self::BadKeying => "a keyed interferer's element length must be positive",
            Self::BadTrial => "a trial needs at least one bit and a frame length above zero",
            Self::SampleRateMismatch => "the modem and channel sample rates differ",
        };
        f.write_str(text)
    }
}

impl std::error::Error for SimError {}
