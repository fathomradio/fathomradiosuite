//! Find the broadcast stations in a capture.
//!
//! Stations stand on a raster that depends on the region. A channel that
//! stands out of the noise is a candidate. An FM candidate must also keep an
//! even level around its own place, as only an FM station heard whole does:
//! noise and the edge of a station next door do not. An AM candidate must
//! show its carrier on the raster.

use crate::broadcast::{DEVIATION_HZ, WIDTH_HZ};
use crate::{DeEmphasis, Demod, Iq, MultiplexDecoder, ReceiverConfig, Spectrum, VirtualReceiver};

/// How much of a capture is looked at, in seconds.
const LOOK_S: f64 = 0.4;
/// Share of the capture's width that is trusted. The rest is where a
/// receiver's filter falls off.
const TRUSTED: f64 = 0.9;
/// Noise bandwidth of the spectrum's window, in bins.
const WINDOW_BINS: f64 = 1.73;
/// Least strength over the noise in the channel, in decibels.
const FM_LEAST_DB: f64 = 8.0;
const AM_LEAST_DB: f64 = 3.0;
/// Largest spread of an FM station's level, as a share of the level. It is
/// 0.52 for noise.
const FM_SPREAD: f64 = 0.3;
/// How far an FM station may be off its place on average, in hertz.
const FM_OFF_HZ: f64 = 25_000.0;
/// How far a carrier may be off its place, in hertz.
const AM_OFF_HZ: f64 = 120.0;
/// Width of an AM channel's sound, both sides.
const AM_WIDTH_HZ: f64 = 8_000.0;

/// The raster stations stand on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StationBand {
    /// FM every 100 kHz from 87.5 to 108 MHz.
    Fm100,
    /// FM every 200 kHz from 87.9 to 107.9 MHz, as in the Americas.
    Fm200,
    /// AM every 9 kHz from 531 to 1602 kHz.
    Am9,
    /// AM every 10 kHz from 530 to 1700 kHz, as in the Americas.
    Am10,
    /// AM every 5 kHz in the shortwave broadcast bands.
    Shortwave,
}

/// Where the ITU lets broadcasters send on shortwave, in any of its regions,
/// as the first and the last channel in hertz.
const SHORTWAVE: [(u32, u32); 15] = [
    (2_300_000, 2_495_000),
    (3_200_000, 3_400_000),
    (3_900_000, 4_000_000),
    (4_750_000, 4_995_000),
    (5_005_000, 5_060_000),
    (5_900_000, 6_200_000),
    (7_200_000, 7_450_000),
    (9_400_000, 9_900_000),
    (11_600_000, 12_100_000),
    (13_570_000, 13_870_000),
    (15_100_000, 15_800_000),
    (17_480_000, 17_900_000),
    (18_900_000, 19_020_000),
    (21_450_000, 21_850_000),
    (25_670_000, 26_100_000),
];

impl StationBand {
    /// The pieces of the band, as their first and last channel in hertz.
    #[must_use]
    pub fn pieces(self) -> &'static [(u32, u32)] {
        match self {
            Self::Fm100 => &[(87_500_000, 108_000_000)],
            Self::Fm200 => &[(87_900_000, 107_900_000)],
            Self::Am9 => &[(531_000, 1_602_000)],
            Self::Am10 => &[(530_000, 1_700_000)],
            Self::Shortwave => &SHORTWAVE,
        }
    }

    /// From one channel to the next, in hertz.
    #[must_use]
    pub fn step(self) -> u32 {
        match self {
            Self::Fm100 => 100_000,
            Self::Fm200 => 200_000,
            Self::Am9 => 9_000,
            Self::Am10 => 10_000,
            Self::Shortwave => 5_000,
        }
    }

    /// Every channel, from the lowest up, in hertz.
    pub fn channels(self) -> impl Iterator<Item = f64> {
        let step = self.step() as usize;
        let pieces = self.pieces().iter();
        pieces
            .flat_map(move |&(first, last)| (first..=last).step_by(step))
            .map(f64::from)
    }

    /// Where to put the center of captures at `rate` so that together they
    /// hold every channel, or nothing when one is too wide for the rate. A
    /// center stands between two channels, where the capture allows it.
    #[must_use]
    pub fn tunings(self, rate: f64) -> Vec<f64> {
        let room = if self.is_fm() { WIDTH_HZ } else { AM_WIDTH_HZ } / 2.0;
        // How far a channel may be from the center. A little is kept back for
        // a receiver that does not tune to the hertz.
        let reach = rate / 2.0 * TRUSTED - room - 200.0;
        let step = f64::from(self.step());
        let mut centers = Vec::new();
        if !(reach >= 0.0 && reach.is_finite()) {
            return centers;
        }
        let mut held = 0.0;
        for from in self.channels() {
            if from <= held {
                continue;
            }
            let between = from + (reach / step - 0.5).floor() * step + step / 2.0;
            let center = if between > from {
                between
            } else {
                from + reach
            };
            centers.push(center);
            held = center + reach;
        }
        centers
    }

    #[must_use]
    pub fn is_fm(self) -> bool {
        matches!(self, Self::Fm100 | Self::Fm200)
    }
}

/// A station that was found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoundStation {
    pub hz: f64,
    /// About how far it is over the noise in its channel, in decibels.
    pub snr_db: f64,
    /// FM only: it sends the pilot of a stereo program.
    pub stereo: bool,
    /// AM only: it stands right on the center of the capture, where many
    /// receivers make a carrier of their own.
    pub at_center: bool,
}

/// Looks through one capture, a candidate at a time, so that it can show how
/// far it is and be dropped at any point.
#[derive(Debug)]
pub struct StationScan {
    band: StationBand,
    samples: Vec<Iq>,
    center_hz: f64,
    rate: f64,
    candidates: Vec<FoundStation>,
    next: usize,
}

impl StationScan {
    /// How many samples to give [`StationScan::new`].
    #[must_use]
    pub fn samples_wanted(rate: f64) -> usize {
        (rate * LOOK_S).ceil().max(0.0) as usize
    }

    /// Look at `samples`, which are of one tuning and without a gap.
    #[must_use]
    pub fn new(samples: Vec<Iq>, center_hz: f64, rate: f64, band: StationBand) -> Self {
        let mut scan = Self {
            band,
            samples,
            center_hz,
            rate,
            candidates: Vec::new(),
            next: 0,
        };
        scan.candidates = scan.look().unwrap_or_default();
        scan
    }

    /// How many candidates there are, and how many have been checked.
    #[must_use]
    pub fn progress(&self) -> (usize, usize) {
        (self.next, self.candidates.len())
    }

    /// Check one more candidate. The outer `None` is the end, the inner one
    /// is no station.
    #[allow(clippy::option_option)]
    pub fn step(&mut self) -> Option<Option<FoundStation>> {
        let found = *self.candidates.get(self.next)?;
        self.next += 1;
        Some(if self.band.is_fm() {
            self.hear(found)
        } else {
            Some(found)
        })
    }

    /// The channels that stand out of the noise.
    fn look(&self) -> Option<Vec<FoundStation>> {
        let fm = self.band.is_fm();
        let fine = if fm { 4_000.0 } else { 30.0 };
        if !(self.rate.is_finite() && self.rate > 0.0 && self.center_hz.is_finite()) {
            return None;
        }
        let size = ((self.rate / fine) as usize)
            .next_power_of_two()
            .clamp(16, 262_144);
        if self.samples.len() < size {
            return None;
        }
        let bin_hz = self.rate / size as f64;
        let line: Vec<f64> = Spectrum::new(size)?
            .line(&self.samples)
            .into_iter()
            .map(|db| 10f64.powf(f64::from(db) / 10.0))
            .collect();
        let bin = |hz: f64| (hz - self.center_hz) / bin_hz + size as f64 / 2.0;
        let reach = self.rate / 2.0 * TRUSTED;
        let (low, high) = (self.center_hz - reach, self.center_hz + reach);
        let trusted = &line[bin(low).ceil() as usize..bin(high) as usize];
        // The quiet fifth, as stations can fill most of the band.
        let mut quiet = trusted.to_vec();
        let mid = quiet.len() / 5;
        let floor = *quiet.select_nth_unstable_by(mid, f64::total_cmp).1;
        let floor = floor.max(1e-20);

        let half = if fm { 80_000.0 } else { AM_OFF_HZ };
        let room = if fm {
            WIDTH_HZ / 2.0
        } else {
            AM_WIDTH_HZ / 2.0
        };
        // Power of a channel, or nothing where the capture does not reach.
        let power = |hz: f64| {
            if hz - room < low || hz + room > high {
                return None;
            }
            let bins = &line[bin(hz - half).round() as usize..=bin(hz + half).round() as usize];
            Some(if fm {
                bins.iter().sum::<f64>() / WINDOW_BINS
            } else {
                bins.iter().copied().fold(0.0, f64::max)
            })
        };
        let noise = if fm {
            floor * 2.0 * half / bin_hz / WINDOW_BINS
        } else {
            floor * AM_WIDTH_HZ / bin_hz / WINDOW_BINS
        };
        let least = if fm { FM_LEAST_DB } else { AM_LEAST_DB };
        let mut found = Vec::new();
        for hz in self.band.channels() {
            let Some(own) = power(hz) else { continue };
            let snr_db = 10.0 * (own / noise).log10();
            if snr_db < least {
                continue;
            }
            // An AM carrier is over all of its own sound. FM is judged by ear.
            let near = f64::from(self.band.step()) / 2.0;
            let from = bin(hz - near).max(0.0) as usize;
            let to = (bin(hz + near) as usize).min(size - 1);
            if fm || line[from..=to].iter().all(|&p| p <= own) {
                found.push(FoundStation {
                    hz,
                    snr_db,
                    stereo: false,
                    at_center: !fm && (hz - self.center_hz).abs() < 2.0 * AM_OFF_HZ,
                });
            }
        }
        Some(found)
    }

    /// Listen to an FM candidate.
    fn hear(&self, candidate: FoundStation) -> Option<FoundStation> {
        let config = ReceiverConfig {
            dial_hz: candidate.hz,
            bandwidth_hz: WIDTH_HZ,
            demod: Demod::Fm {
                deviation_hz: DEVIATION_HZ,
            },
            audio_rate_hz: 2.0 * WIDTH_HZ,
        };
        let mut rx = VirtualReceiver::new(config, self.center_hz, self.rate).ok()?;
        let settled = (rx.settle_samples() as usize).min(self.samples.len());
        let mut multiplex = Vec::new();
        rx.process(&self.samples[..settled], &mut multiplex);
        multiplex.clear();
        rx.take_level();
        rx.process(&self.samples[settled..], &mut multiplex);
        let (mean, square) = rx.take_level()?;
        let spread = (square / (mean * mean) - 1.0).max(0.0).sqrt();
        let off_hz = multiplex.iter().map(|&x| f64::from(x)).sum::<f64>() / multiplex.len() as f64
            * DEVIATION_HZ;
        if spread > FM_SPREAD || off_hz.abs() > FM_OFF_HZ {
            return None;
        }
        let mut decoder = MultiplexDecoder::new(rx.audio_rate(), DeEmphasis::Us50).ok()?;
        decoder.process(&multiplex, &mut Vec::new());
        Some(FoundStation {
            stereo: decoder.stereo().pilot,
            ..candidate
        })
    }
}
