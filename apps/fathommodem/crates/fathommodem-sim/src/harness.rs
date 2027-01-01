// SPDX-License-Identifier: GPL-2.0-or-later

//! Bit-error-rate and throughput measurement.
//!
//! A trial sends one burst of random bits through a [`Modem`] and a
//! [`Channel`], demodulates it, and counts bit errors and frame errors.
//! A frame is `frame_bits` consecutive bits and is good only when every
//! bit in it is right. Throughput is the payload of the good frames
//! divided by the air time of the burst. Bits left over after the last
//! whole frame count toward the bit-error rate only.
//!
//! The same seed gives the same bits, fading, interference and noise at
//! every SNR, so points on one curve differ only in the noise level.

use crate::channel::{Channel, ChannelConfig};
use crate::error::SimError;
use crate::rng::{derive_seed, Rng};

/// A modulator and demodulator pair under test.
pub trait Modem {
    /// Audio sample rate in hertz.
    fn sample_rate(&self) -> u32;
    /// Raw bit rate in bits per second, before any framing overhead.
    fn bit_rate(&self) -> f64;
    /// Turn bits into audio samples.
    fn modulate(&mut self, bits: &[bool]) -> Vec<f64>;
    /// Recover `bit_count` bits from received samples. The samples are
    /// aligned with the ones [`Modem::modulate`] produced.
    fn demodulate(&mut self, samples: &[f64], bit_count: usize) -> Vec<bool>;
}

/// Size and seed of one trial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trial {
    /// Number of bits to send.
    pub bit_count: usize,
    /// Bits per frame.
    pub frame_bits: usize,
    /// Master seed for the bits and the channel. Must be non-zero.
    pub seed: u64,
}

/// Counts from one trial.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measurement {
    /// SNR in the channel's reference bandwidth, or `None` without noise.
    pub snr_db: Option<f64>,
    /// Reference bandwidth of the SNR, in hertz.
    pub noise_bandwidth_hz: f64,
    /// Raw bit rate of the modem.
    pub bit_rate: f64,
    /// Bits sent.
    pub bits: usize,
    /// Bits received wrong, including any the demodulator did not return.
    pub bit_errors: usize,
    /// Bits per frame.
    pub frame_bits: usize,
    /// Whole frames sent.
    pub frames: usize,
    /// Frames with at least one bit error.
    pub frame_errors: usize,
    /// Length of the burst on the air, in seconds.
    pub airtime_s: f64,
}

impl Measurement {
    /// Bit-error rate.
    #[must_use]
    pub fn ber(&self) -> f64 {
        self.bit_errors as f64 / self.bits as f64
    }

    /// Frame-error rate, or `None` when no whole frame was sent.
    #[must_use]
    pub fn fer(&self) -> Option<f64> {
        (self.frames > 0).then_some(self.frame_errors as f64 / self.frames as f64)
    }

    /// Payload bits per second carried in good frames.
    #[must_use]
    pub fn throughput_bps(&self) -> f64 {
        ((self.frames - self.frame_errors) * self.frame_bits) as f64 / self.airtime_s
    }

    /// Energy per bit over noise density, in dB, from the SNR.
    #[must_use]
    pub fn eb_n0_db(&self) -> Option<f64> {
        self.snr_db
            .map(|snr| snr + 10.0 * (self.noise_bandwidth_hz / self.bit_rate).log10())
    }
}

/// The transmitted side of one trial, ready to send through a channel.
#[derive(Clone, Debug)]
pub struct Burst {
    /// Bits sent.
    pub bits: Vec<bool>,
    /// Modulated audio samples.
    pub tx: Vec<f64>,
}

/// Check a trial, draw its bits, modulate them, and build the channel.
///
/// [`measure`] is `prepare`, [`Channel::run`], the demodulator, and
/// [`score`]. Callers that run the receiver some other way, such as a
/// threaded pipeline, use the same three steps and get the same result.
pub fn prepare(
    modem: &mut dyn Modem,
    config: &ChannelConfig,
    trial: Trial,
) -> Result<(Burst, Channel), SimError> {
    if trial.bit_count == 0 || trial.frame_bits == 0 {
        return Err(SimError::BadTrial);
    }
    if modem.sample_rate() != config.sample_rate {
        return Err(SimError::SampleRateMismatch);
    }
    let mut rng = Rng::new(derive_seed(trial.seed, 0x100)).ok_or(SimError::BadSeed)?;
    if trial.seed == 0 {
        return Err(SimError::BadSeed);
    }
    let bits: Vec<bool> = (0..trial.bit_count).map(|_| rng.next_bool()).collect();
    let tx = modem.modulate(&bits);
    let signal_power = tx.iter().map(|x| x * x).sum::<f64>() / tx.len().max(1) as f64;
    let channel = Channel::new(config, signal_power, derive_seed(trial.seed, 0x200))?;
    Ok((Burst { bits, tx }, channel))
}

/// Count the errors in `decided` against the burst and build the
/// measurement. Bits missing from `decided` count as errors.
#[must_use]
pub fn score(
    burst: &Burst,
    decided: &[bool],
    config: &ChannelConfig,
    trial: Trial,
    bit_rate: f64,
) -> Measurement {
    let bits = &burst.bits;
    let wrong = |index: usize| decided.get(index) != Some(&bits[index]);
    let bit_errors = (0..bits.len()).filter(|&i| wrong(i)).count();
    let frames = bits.len() / trial.frame_bits;
    let frame_errors = (0..frames)
        .filter(|frame| {
            let start = frame * trial.frame_bits;
            (start..start + trial.frame_bits).any(wrong)
        })
        .count();
    Measurement {
        snr_db: config.snr_db,
        noise_bandwidth_hz: config.noise_bandwidth_hz,
        bit_rate,
        bits: bits.len(),
        bit_errors,
        frame_bits: trial.frame_bits,
        frames,
        frame_errors,
        airtime_s: burst.tx.len() as f64 / f64::from(config.sample_rate),
    }
}

/// Run one trial of `modem` over the channel described by `config`.
pub fn measure(
    modem: &mut dyn Modem,
    config: &ChannelConfig,
    trial: Trial,
) -> Result<Measurement, SimError> {
    let (burst, mut channel) = prepare(modem, config, trial)?;
    let rx = channel.run(&burst.tx);
    let decided = modem.demodulate(&rx, burst.bits.len());
    Ok(score(&burst, &decided, config, trial, modem.bit_rate()))
}

/// A demodulator that takes audio in blocks of any length, as it
/// arrives, and returns bits as soon as they are decided.
pub trait StreamReceiver {
    /// Take the next block of samples and append any decided bits to
    /// `bits`. Blocks continue where the previous one ended.
    fn push(&mut self, samples: &[f64], bits: &mut Vec<bool>);
}

/// A [`Modem`] whose receiver can also run on a stream.
///
/// For the same samples, the stream receiver decides the same bits as
/// [`Modem::demodulate`], however the samples are split into blocks.
pub trait StreamingModem: Modem {
    /// Stream receiver type.
    type Receiver: StreamReceiver + Send;
    /// A receiver at the start of a stream.
    fn receiver(&self) -> Self::Receiver;
}

/// Reference modem: non-coherent binary FSK at 100 baud, with tones at
/// 1500 Hz and 1600 Hz.
///
/// It is a yardstick for the simulator and the harness, not part of the
/// modem. Its error rates have closed forms, `exp(-Eb/N0 / 2) / 2` on
/// AWGN and `1 / (2 + Eb/N0)` on slow Rayleigh fading, so it checks that
/// the channel and the SNR bookkeeping are right. The receiver assumes
/// symbol timing and does no frequency tracking.
#[derive(Clone, Debug)]
pub struct ReferenceFsk {
    sample_rate: u32,
    samples_per_symbol: usize,
}

impl ReferenceFsk {
    /// Symbol rate in baud.
    pub const BAUD: u32 = 100;
    /// Tone for a zero bit, in hertz.
    pub const ZERO_HZ: f64 = 1500.0;
    /// Tone for a one bit, in hertz.
    pub const ONE_HZ: f64 = 1600.0;

    /// Build the modem. The sample rate must be a multiple of 100 Hz and
    /// within the channel's supported range.
    pub fn new(sample_rate: u32) -> Result<Self, SimError> {
        if !sample_rate.is_multiple_of(Self::BAUD)
            || !(crate::channel::MIN_SAMPLE_RATE..=crate::channel::MAX_SAMPLE_RATE)
                .contains(&sample_rate)
        {
            return Err(SimError::BadSampleRate);
        }
        Ok(Self {
            sample_rate,
            samples_per_symbol: (sample_rate / Self::BAUD) as usize,
        })
    }

    fn tone_energy(&self, symbol: &[f64], start: usize, freq: f64) -> f64 {
        let fs = f64::from(self.sample_rate);
        let (mut re, mut im) = (0.0, 0.0);
        for (k, x) in symbol.iter().enumerate() {
            let angle = std::f64::consts::TAU * freq * (start + k) as f64 / fs;
            let (sin, cos) = angle.sin_cos();
            re += x * cos;
            im -= x * sin;
        }
        re * re + im * im
    }

    /// Decide one symbol that starts at sample `start` of the burst.
    fn decide(&self, symbol: &[f64], start: usize) -> bool {
        self.tone_energy(symbol, start, Self::ONE_HZ)
            > self.tone_energy(symbol, start, Self::ZERO_HZ)
    }
}

impl Modem for ReferenceFsk {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn bit_rate(&self) -> f64 {
        f64::from(Self::BAUD)
    }

    fn modulate(&mut self, bits: &[bool]) -> Vec<f64> {
        let fs = f64::from(self.sample_rate);
        let sps = self.samples_per_symbol;
        let mut out = Vec::with_capacity(bits.len() * sps);
        // Both tones complete whole cycles in a symbol, so the phase is
        // continuous across symbol boundaries.
        for (index, &bit) in bits.iter().enumerate() {
            let freq = if bit { Self::ONE_HZ } else { Self::ZERO_HZ };
            for k in 0..sps {
                let n = index * sps + k;
                out.push((std::f64::consts::TAU * freq * n as f64 / fs).cos());
            }
        }
        out
    }

    fn demodulate(&mut self, samples: &[f64], bit_count: usize) -> Vec<bool> {
        let sps = self.samples_per_symbol;
        samples
            .chunks_exact(sps)
            .take(bit_count)
            .enumerate()
            .map(|(index, symbol)| self.decide(symbol, index * sps))
            .collect()
    }
}

/// Stream receiver for [`ReferenceFsk`].
#[derive(Clone, Debug)]
pub struct FskReceiver {
    modem: ReferenceFsk,
    pending: Vec<f64>,
    next_start: usize,
}

impl StreamReceiver for FskReceiver {
    fn push(&mut self, samples: &[f64], bits: &mut Vec<bool>) {
        let sps = self.modem.samples_per_symbol;
        self.pending.extend_from_slice(samples);
        let whole = self.pending.len() / sps * sps;
        for symbol in self.pending[..whole].chunks_exact(sps) {
            bits.push(self.modem.decide(symbol, self.next_start));
            self.next_start += sps;
        }
        self.pending.drain(..whole);
    }
}

impl StreamingModem for ReferenceFsk {
    type Receiver = FskReceiver;

    fn receiver(&self) -> FskReceiver {
        FskReceiver {
            modem: self.clone(),
            pending: Vec::with_capacity(self.samples_per_symbol),
            next_start: 0,
        }
    }
}

/// Soft-decision stream receiver for [`ReferenceFsk`], for measuring
/// codes with the harness.
///
/// For each symbol it gives a log-likelihood ratio, positive for a 0
/// bit: the difference of the two tone energies over the noise energy
/// in one tone. The noise energy is a running average of the weaker
/// tone's energy over about 32 symbols, so the values shrink during a
/// fade. Like [`FskReceiver`], it assumes symbol timing.
#[derive(Clone, Debug)]
pub struct FskSoftReceiver {
    modem: ReferenceFsk,
    pending: Vec<f64>,
    next_start: usize,
    noise: Option<f64>,
}

impl FskSoftReceiver {
    /// Weight of each new symbol in the noise average.
    const NOISE_WEIGHT: f64 = 1.0 / 32.0;
    /// Largest LLR magnitude returned.
    const LIMIT: f64 = 64.0;

    /// Take the next block of samples and append one LLR per completed
    /// symbol to `llrs`. Blocks continue where the previous one ended.
    pub fn push(&mut self, samples: &[f64], llrs: &mut Vec<f32>) {
        let sps = self.modem.samples_per_symbol;
        self.pending.extend_from_slice(samples);
        let whole = self.pending.len() / sps * sps;
        for symbol in self.pending[..whole].chunks_exact(sps) {
            let zero = self
                .modem
                .tone_energy(symbol, self.next_start, ReferenceFsk::ZERO_HZ);
            let one = self
                .modem
                .tone_energy(symbol, self.next_start, ReferenceFsk::ONE_HZ);
            self.next_start += sps;
            let weaker = zero.min(one);
            let noise = match self.noise {
                Some(noise) => noise + Self::NOISE_WEIGHT * (weaker - noise),
                None => weaker,
            };
            self.noise = Some(noise);
            // Keep a floor so a noiseless channel gives large, finite values.
            let floor = 1e-9 * (zero + one) + f64::MIN_POSITIVE;
            let llr = (zero - one) / noise.max(floor);
            llrs.push(llr.clamp(-Self::LIMIT, Self::LIMIT) as f32);
        }
        self.pending.drain(..whole);
    }
}

impl ReferenceFsk {
    /// A soft-decision receiver at the start of a stream.
    #[must_use]
    pub fn soft_receiver(&self) -> FskSoftReceiver {
        FskSoftReceiver {
            modem: self.clone(),
            pending: Vec::with_capacity(self.samples_per_symbol),
            next_start: 0,
            noise: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{measure, prepare, Modem, ReferenceFsk, StreamReceiver, StreamingModem, Trial};
    use crate::channel::ChannelConfig;
    use crate::error::SimError;

    #[test]
    fn clean_channel_has_no_errors() {
        let mut modem = ReferenceFsk::new(8000).expect("modem");
        let trial = Trial {
            bit_count: 1000,
            frame_bits: 100,
            seed: 1,
        };
        let m = measure(&mut modem, &ChannelConfig::clean(8000), trial).expect("measure");
        assert_eq!(m.bit_errors, 0);
        assert_eq!(m.frames, 10);
        assert_eq!(m.fer(), Some(0.0));
        assert!((m.airtime_s - 10.0).abs() < 1e-9);
        assert!((m.throughput_bps() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn awgn_matches_the_closed_form_error_rate() {
        // Eb/N0 = 8 dB. The SNR in 3000 Hz is Eb/N0 - 10 log10(30).
        let eb_n0_db: f64 = 8.0;
        let mut config = ChannelConfig::clean(8000);
        config.snr_db = Some(eb_n0_db - 10.0 * 30.0_f64.log10());
        let mut modem = ReferenceFsk::new(8000).expect("modem");
        let trial = Trial {
            bit_count: 20_000,
            frame_bits: 256,
            seed: 0x5157,
        };
        let m = measure(&mut modem, &config, trial).expect("measure");
        let expected = 0.5 * (-(10.0_f64.powf(eb_n0_db / 10.0)) / 2.0).exp();
        let ratio = m.ber() / expected;
        assert!(
            (0.8..1.25).contains(&ratio),
            "BER {} against {expected}",
            m.ber()
        );
        assert!((m.eb_n0_db().expect("snr") - eb_n0_db).abs() < 1e-9);
    }

    #[test]
    fn the_stream_receiver_matches_the_batch_demodulator() {
        let mut modem = ReferenceFsk::new(8000).expect("modem");
        let mut config = ChannelConfig::clean(8000);
        config.snr_db = Some(-12.0);
        let trial = Trial {
            bit_count: 500,
            frame_bits: 50,
            seed: 7,
        };
        let (burst, mut channel) = prepare(&mut modem, &config, trial).expect("prepare");
        let rx = channel.run(&burst.tx);
        let batch = modem.demodulate(&rx, burst.bits.len());
        let mut receiver = modem.receiver();
        let mut streamed = Vec::new();
        for block in rx.chunks(37) {
            receiver.push(block, &mut streamed);
        }
        assert_eq!(streamed, batch);
        assert!(batch.iter().zip(&burst.bits).any(|(a, b)| a != b));
    }

    #[test]
    fn soft_decisions_agree_with_hard_ones() {
        let mut modem = ReferenceFsk::new(8000).expect("modem");
        let mut config = ChannelConfig::clean(8000);
        config.snr_db = Some(-8.0);
        let trial = Trial {
            bit_count: 400,
            frame_bits: 50,
            seed: 11,
        };
        let (burst, mut channel) = prepare(&mut modem, &config, trial).expect("prepare");
        let rx = channel.run(&burst.tx);
        let hard = modem.demodulate(&rx, burst.bits.len());
        let mut soft = Vec::new();
        let mut receiver = modem.soft_receiver();
        for block in rx.chunks(53) {
            receiver.push(block, &mut soft);
        }
        assert_eq!(soft.len(), hard.len());
        for (llr, bit) in soft.iter().zip(&hard) {
            assert_eq!(*llr < 0.0, *bit);
        }
        // Wrong decisions are less confident than right ones on average.
        let mean = |right: bool| {
            let picked: Vec<f32> = soft
                .iter()
                .zip(hard.iter().zip(&burst.bits))
                .filter(|(_, (h, b))| (h == b) == right)
                .map(|(l, _)| l.abs())
                .collect();
            picked.iter().sum::<f32>() / picked.len().max(1) as f32
        };
        assert!(mean(false) < 0.5 * mean(true));
    }

    #[test]
    fn missing_bits_count_as_errors() {
        struct Short;
        impl Modem for Short {
            fn sample_rate(&self) -> u32 {
                8000
            }
            fn bit_rate(&self) -> f64 {
                100.0
            }
            fn modulate(&mut self, bits: &[bool]) -> Vec<f64> {
                vec![0.5; bits.len() * 80]
            }
            fn demodulate(&mut self, _samples: &[f64], _bit_count: usize) -> Vec<bool> {
                Vec::new()
            }
        }
        let trial = Trial {
            bit_count: 64,
            frame_bits: 32,
            seed: 3,
        };
        let m = measure(&mut Short, &ChannelConfig::clean(8000), trial).expect("measure");
        assert_eq!(m.bit_errors, 64);
        assert_eq!(m.frame_errors, 2);
        assert_eq!(m.throughput_bps(), 0.0);
    }

    #[test]
    fn rejects_bad_trials() {
        let mut modem = ReferenceFsk::new(8000).expect("modem");
        let config = ChannelConfig::clean(8000);
        let empty = Trial {
            bit_count: 0,
            frame_bits: 8,
            seed: 1,
        };
        assert_eq!(
            measure(&mut modem, &config, empty).err(),
            Some(SimError::BadTrial)
        );
        let zero_seed = Trial {
            bit_count: 8,
            frame_bits: 8,
            seed: 0,
        };
        assert_eq!(
            measure(&mut modem, &config, zero_seed).err(),
            Some(SimError::BadSeed)
        );
        assert_eq!(
            measure(&mut modem, &ChannelConfig::clean(12000), zero_seed).err(),
            Some(SimError::SampleRateMismatch)
        );
        assert_eq!(ReferenceFsk::new(8050).err(), Some(SimError::BadSampleRate));
    }
}
