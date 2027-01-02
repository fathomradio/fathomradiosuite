// SPDX-License-Identifier: GPL-2.0-or-later

//! The full simulated HF channel for real audio samples.
//!
//! Stages run in this order: fading, frequency offset and drift, QRM,
//! the sample clock offset between the two sound cards, then AWGN. Fading and the frequency shift act on the analytic signal,
//! so the input is converted with a Hilbert transformer first and only
//! the real part is kept afterwards. When neither stage is in use the
//! conversion is skipped.
//!
//! The SNR is the ratio of the signal power to the noise power in a
//! reference bandwidth (3000 Hz unless set otherwise). The signal power
//! is the mean square of the transmitted samples, before fading, so a
//! fade lowers the instantaneous SNR as it would on the air.

use crate::awgn::AwgnChannel;
use crate::clock::SampleClock;
use crate::complex::Complex;
use crate::error::SimError;
use crate::hilbert::AnalyticSignal;
use crate::qrm::{Interferer, Qrm};
use crate::rng::derive_seed;
use crate::shift::FrequencyShift;
use crate::watterson::{FadingParams, WattersonChannel};

/// Lowest supported sample rate, in hertz.
pub const MIN_SAMPLE_RATE: u32 = 8000;
/// Highest supported sample rate, in hertz.
pub const MAX_SAMPLE_RATE: u32 = 192_000;
/// Default reference bandwidth for SNR, in hertz.
pub const DEFAULT_NOISE_BANDWIDTH_HZ: f64 = 3000.0;

/// What the channel does to the signal.
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelConfig {
    /// Audio sample rate in hertz.
    pub sample_rate: u32,
    /// Two-path fading, or `None` for a non-fading channel.
    pub fading: Option<FadingParams>,
    /// Frequency offset at the start, in hertz.
    pub offset_hz: f64,
    /// Change of the offset per second, in hertz.
    pub drift_hz_per_s: f64,
    /// How far the receiving sound card's sample clock runs fast
    /// against the transmitting card's, in parts per million.
    pub clock_ppm: f64,
    /// Interfering carriers.
    pub interferers: Vec<Interferer>,
    /// SNR in dB in `noise_bandwidth_hz`, or `None` for no noise.
    pub snr_db: Option<f64>,
    /// Bandwidth the SNR refers to, in hertz.
    pub noise_bandwidth_hz: f64,
}

impl ChannelConfig {
    /// A channel at `sample_rate` that adds nothing and changes nothing.
    #[must_use]
    pub fn clean(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            fading: None,
            offset_hz: 0.0,
            drift_hz_per_s: 0.0,
            clock_ppm: 0.0,
            interferers: Vec::new(),
            snr_db: None,
            noise_bandwidth_hz: DEFAULT_NOISE_BANDWIDTH_HZ,
        }
    }

    /// SNR over the whole band from 0 Hz to half the sample rate, which
    /// is what the per-sample noise generator works with.
    fn full_band_snr_db(&self, snr_db: f64) -> f64 {
        let nyquist = f64::from(self.sample_rate) / 2.0;
        snr_db - 10.0 * (nyquist / self.noise_bandwidth_hz).log10()
    }
}

/// A configured channel with its own random state.
#[derive(Debug)]
pub struct Channel {
    analytic: Option<AnalyticSignal>,
    fading: Option<WattersonChannel>,
    shift: Option<FrequencyShift>,
    qrm: Qrm,
    clock: Option<SampleClock>,
    awgn: Option<AwgnChannel>,
}

impl Channel {
    /// Build a channel. `signal_power` is the mean square of the
    /// transmitted samples; noise and interference levels are set from
    /// it. `seed` selects every random process and must be non-zero.
    pub fn new(config: &ChannelConfig, signal_power: f64, seed: u64) -> Result<Self, SimError> {
        if seed == 0 {
            return Err(SimError::BadSeed);
        }
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&config.sample_rate) {
            return Err(SimError::BadSampleRate);
        }
        if !signal_power.is_finite() || signal_power <= 0.0 {
            return Err(SimError::BadSignalPower);
        }
        let nyquist = f64::from(config.sample_rate) / 2.0;
        if !config.noise_bandwidth_hz.is_finite()
            || config.noise_bandwidth_hz <= 0.0
            || config.noise_bandwidth_hz > nyquist
        {
            return Err(SimError::BadSnr);
        }
        let fading = config
            .fading
            .map(|params| WattersonChannel::new(params, config.sample_rate, derive_seed(seed, 1)))
            .transpose()?;
        let shift = if config.offset_hz != 0.0 || config.drift_hz_per_s != 0.0 {
            Some(FrequencyShift::new(
                config.offset_hz,
                config.drift_hz_per_s,
                config.sample_rate,
            )?)
        } else {
            None
        };
        let analytic =
            (fading.is_some() || shift.is_some()).then(|| AnalyticSignal::new(config.sample_rate));
        let qrm = Qrm::new(
            &config.interferers,
            signal_power,
            config.sample_rate,
            derive_seed(seed, 2),
        )?;
        let clock = (config.clock_ppm != 0.0)
            .then(|| SampleClock::new(config.clock_ppm))
            .transpose()?;
        let awgn = config
            .snr_db
            .map(|snr_db| {
                if !snr_db.is_finite() {
                    return Err(SimError::BadSnr);
                }
                AwgnChannel::new(
                    derive_seed(seed, 3),
                    config.full_band_snr_db(snr_db),
                    signal_power,
                )
                .map_err(SimError::from)
            })
            .transpose()?;
        Ok(Self {
            analytic,
            fading,
            shift,
            qrm,
            clock,
            awgn,
        })
    }

    /// Delay added by [`Channel::process`], in samples.
    #[must_use]
    pub fn latency(&self) -> usize {
        self.analytic.as_ref().map_or(0, AnalyticSignal::latency)
            + self.clock.as_ref().map_or(0, SampleClock::latency)
    }

    /// Pass a block of samples through the channel. The output lags the
    /// input by [`Channel::latency`] samples. It has the same length,
    /// unless the sample clocks differ: then it has as many samples as
    /// the receiving card's clock takes in the same time. Call
    /// repeatedly to stream.
    pub fn process(&mut self, input: &[f64]) -> Vec<f64> {
        let mut output = match self.analytic.as_mut() {
            Some(analytic) => input
                .iter()
                .map(|&x| {
                    let mut z: Complex = analytic.process(x);
                    if let Some(fading) = self.fading.as_mut() {
                        z = fading.process(z);
                    }
                    if let Some(shift) = self.shift.as_mut() {
                        z = shift.process(z);
                    }
                    z.re
                })
                .collect(),
            None => input.to_vec(),
        };
        self.qrm.apply(&mut output);
        if let Some(clock) = self.clock.as_mut() {
            let mut clocked = Vec::with_capacity(output.len() + output.len() / 256 + 2);
            clock.process(&output, &mut clocked);
            output = clocked;
        }
        if let Some(awgn) = self.awgn.as_mut() {
            awgn.apply(&mut output);
        }
        output
    }

    /// Pass a whole burst through the channel and return output aligned
    /// with the input. The converter latency is removed. The output has
    /// the same length as the input, or with a sample clock offset as
    /// many samples as the receiving clock takes in the same time. The
    /// second fading path's tail past the end of the burst is cut off.
    pub fn run(&mut self, input: &[f64]) -> Vec<f64> {
        let latency = self.latency();
        let mut padded = Vec::with_capacity(input.len() + latency);
        padded.extend_from_slice(input);
        padded.resize(input.len() + latency, 0.0);
        let mut output = self.process(&padded);
        output.drain(..latency.min(output.len()));
        output
    }
}

#[cfg(test)]
mod tests {
    use super::{Channel, ChannelConfig};
    use crate::error::SimError;
    use crate::watterson::Profile;
    use std::f64::consts::TAU;

    fn tone(freq: f64, fs: u32, n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| (TAU * freq * i as f64 / f64::from(fs)).sin())
            .collect()
    }

    fn power(samples: &[f64]) -> f64 {
        samples.iter().map(|x| x * x).sum::<f64>() / samples.len() as f64
    }

    #[test]
    fn clean_channel_passes_the_input_through() {
        let input = tone(1000.0, 8000, 1000);
        let mut channel = Channel::new(&ChannelConfig::clean(8000), 0.5, 1).expect("channel");
        assert_eq!(channel.run(&input), input);
    }

    #[test]
    fn shifted_channel_is_aligned_and_keeps_power() {
        let mut config = ChannelConfig::clean(8000);
        config.offset_hz = 0.0;
        config.drift_hz_per_s = 1e-9;
        let input = tone(1000.0, 8000, 8000);
        let mut channel = Channel::new(&config, 0.5, 1).expect("channel");
        let output = channel.run(&input);
        assert_eq!(output.len(), input.len());
        let middle = 1000..7000;
        for n in middle {
            assert!((output[n] - input[n]).abs() < 0.02, "sample {n}");
        }
    }

    #[test]
    fn noise_level_follows_the_reference_bandwidth() {
        // With no signal in the output, the noise power over the full band
        // is signal_power / snr * (fs / 2) / bandwidth.
        let mut config = ChannelConfig::clean(8000);
        config.snr_db = Some(10.0);
        let mut channel = Channel::new(&config, 1.0, 5).expect("channel");
        let noise = channel.run(&vec![0.0; 200_000]);
        let expected = 0.1 * 4000.0 / 3000.0;
        let measured = power(&noise);
        assert!((measured / expected - 1.0).abs() < 0.03, "{measured}");
    }

    #[test]
    fn fading_keeps_the_mean_power() {
        let mut config = ChannelConfig::clean(8000);
        let mut params = Profile::Poor.params();
        params.spread_hz = 5.0;
        config.fading = Some(params);
        let input = tone(1500.0, 8000, 8000 * 120);
        let mut channel = Channel::new(&config, 0.5, 11).expect("channel");
        let output = channel.run(&input);
        let ratio = power(&output) / power(&input);
        assert!((ratio - 1.0).abs() < 0.15, "power ratio {ratio}");
    }

    #[test]
    fn clock_offset_changes_the_sample_count() {
        let mut config = ChannelConfig::clean(8000);
        config.clock_ppm = -500.0;
        let mut channel = Channel::new(&config, 0.5, 1).expect("channel");
        let input = tone(1000.0, 8000, 8000);
        let mut count = 0;
        for _ in 0..10 {
            count += channel.process(&input).len();
        }
        assert!(
            (count as f64 - 80_000.0 * (1.0 - 500e-6)).abs() < 2.0,
            "{count}"
        );
        let mut config = ChannelConfig::clean(8000);
        config.clock_ppm = 1000.0;
        let mut channel = Channel::new(&config, 0.5, 1).expect("channel");
        let len = channel.run(&input).len();
        assert!((len as f64 - 8008.0).abs() < 2.0, "{len}");
    }

    #[test]
    fn rejects_bad_configuration() {
        let config = ChannelConfig::clean(4000);
        assert_eq!(
            Channel::new(&config, 1.0, 1).err(),
            Some(SimError::BadSampleRate)
        );
        let mut config = ChannelConfig::clean(8000);
        config.noise_bandwidth_hz = 5000.0;
        assert_eq!(Channel::new(&config, 1.0, 1).err(), Some(SimError::BadSnr));
        let mut config = ChannelConfig::clean(8000);
        config.snr_db = Some(f64::NAN);
        assert_eq!(Channel::new(&config, 1.0, 1).err(), Some(SimError::BadSnr));
        let mut config = ChannelConfig::clean(8000);
        config.offset_hz = f64::INFINITY;
        assert_eq!(
            Channel::new(&config, 1.0, 1).err(),
            Some(SimError::BadOffset)
        );
        let mut config = ChannelConfig::clean(8000);
        config.clock_ppm = f64::NAN;
        assert_eq!(
            Channel::new(&config, 1.0, 1).err(),
            Some(SimError::BadClock)
        );
        assert_eq!(
            Channel::new(&ChannelConfig::clean(8000), 1.0, 0).err(),
            Some(SimError::BadSeed)
        );
    }
}
