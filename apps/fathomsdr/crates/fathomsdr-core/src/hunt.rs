//! Listening at many frequencies of one capture at once.
//!
//! [`Hunt`] takes a list of stations, as frequency and mode, and says for
//! each whether a signal stood out of the noise in the last seconds. It adds
//! up the bins of one spectrum, so a hundred stations cost no more than one.
//! It tells that something is there and not what it is.

use std::collections::VecDeque;

use fathom_dsp::{Complex32, Fft, Window};

use crate::Block;

/// Bins are at most this wide, Hz.
const BIN_HZ: f64 = 25.0;
/// Seconds of capture for one measurement.
const MEASURE_S: f64 = 0.2;
/// A signal is told for this many seconds after it was heard, so that a pause
/// between two words or two calls is no silence.
const KEPT_S: f64 = 10.0;
/// The part of the capture that is used. Filters cut off its edges.
const USABLE: f64 = 0.9;
/// Next to the middle of the capture a receiver often makes a signal of its
/// own.
const MIDDLE_HZ: f64 = 60.0;
/// A signal this far above the noise counts, dB, as in the scanner.
pub const OPEN_DB: f64 = 8.0;
/// Below this the lower sideband is usual, Hz.
const LSB_BELOW_HZ: f64 = 10e6;
/// On 60 m the upper one is.
const SIXTY_M_HZ: std::ops::Range<f64> = 5.0e6..5.5e6;

/// A station to listen for.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    /// The dial frequency, Hz.
    pub freq_hz: f64,
    /// Such as `CW`, `SSB` or `LSB`.
    pub mode: String,
}

/// Where the signal of a mode is, from its dial frequency, Hz. `None` for a
/// mode that this cannot tell, such as a digital one, where many stations
/// share a channel and only a decoder knows them apart.
fn around(wanted: &Wanted) -> Option<(f64, f64)> {
    let upper = (300.0, 2_700.0);
    let lower = (-2_700.0, -300.0);
    let f = wanted.freq_hz;
    Some(match wanted.mode.to_ascii_uppercase().as_str() {
        "CW" | "CWR" | "CW-R" => (-250.0, 250.0),
        "USB" => upper,
        "LSB" => lower,
        "SSB" | "PHONE" if f < LSB_BELOW_HZ && !SIXTY_M_HZ.contains(&f) => lower,
        "SSB" | "PHONE" => upper,
        "AM" => (-3_000.0, 3_000.0),
        "FM" | "NFM" => (-6_000.0, 6_000.0),
        "RTTY" => (-300.0, 300.0),
        _ => return None,
    })
}

/// One station and what was heard there lately.
#[derive(Debug)]
struct Ear {
    wanted: Wanted,
    /// Time and SNR of the last measurements.
    heard: VecDeque<(f64, f64)>,
}

/// What was heard at one station.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub wanted: Wanted,
    /// The best of the last seconds, dB. `None` when nothing stood out.
    pub snr_db: Option<f64>,
}

/// Listens at every wanted station that the capture holds.
#[derive(Debug)]
pub struct Hunt {
    fft: Fft,
    window: Vec<f32>,
    frame: Vec<Complex32>,
    filled: usize,
    sum: Vec<f64>,
    frames: usize,
    /// Frames for one measurement.
    average: usize,
    rate: f64,
    center_hz: Option<f64>,
    epoch: Option<usize>,
    /// Seconds of capture that were heard.
    clock: f64,
    ears: Vec<Ear>,
}

impl Hunt {
    /// For a capture of `rate` complex samples a second. `None` for a rate
    /// that no receiver has.
    #[must_use]
    pub fn new(rate: f64) -> Option<Self> {
        if !(1_000.0..=50e6).contains(&rate) {
            return None;
        }
        let size = ((rate / BIN_HZ).ceil() as usize).next_power_of_two();
        let mut window = vec![0.0; size];
        Window::Blackman.periodic(&mut window);
        Some(Self {
            fft: Fft::new(size).ok()?,
            window,
            frame: vec![Complex32::default(); size],
            filled: 0,
            sum: vec![0.0; size],
            frames: 0,
            average: ((rate * MEASURE_S / size as f64).round() as usize).max(1),
            rate,
            center_hz: None,
            epoch: None,
            clock: 0.0,
            ears: Vec::new(),
        })
    }

    /// The lowest and highest frequency that is listened to, Hz, once the
    /// centre is known.
    #[must_use]
    pub fn range(&self) -> Option<(f64, f64)> {
        let half = self.rate * USABLE / 2.0;
        self.center_hz.map(|c| (c - half, c + half))
    }

    /// Listen for these from now on. What was heard at one that stays is
    /// kept.
    pub fn want(&mut self, wanted: Vec<Wanted>) {
        let mut old = std::mem::take(&mut self.ears);
        self.ears = wanted
            .into_iter()
            .map(|wanted| {
                let at = old.iter().position(|e| e.wanted == wanted);
                let heard = at.map(|at| old.swap_remove(at).heard);
                Ear {
                    wanted,
                    heard: heard.unwrap_or_default(),
                }
            })
            .collect();
    }

    /// What was heard was not the band, such as the own transmitter. It is
    /// forgotten as far as it is not measured yet.
    pub fn skip(&mut self) {
        self.filled = 0;
        self.frames = 0;
        self.sum.fill(0.0);
    }

    /// Take the next samples.
    pub fn push(&mut self, block: &Block) {
        if self.epoch != Some(block.epoch) || block.discontinuity {
            self.skip();
        }
        if self.center_hz != block.center_hz {
            // Another part of the band. The old measurements still hold for
            // the stations that it has, too.
            self.center_hz = block.center_hz;
        }
        self.epoch = Some(block.epoch);
        for &[re, im] in &block.samples {
            let w = self.window[self.filled];
            self.frame[self.filled] = Complex32::new(re * w, im * w);
            self.filled += 1;
            if self.filled == self.frame.len() {
                self.filled = 0;
                self.fft.forward(&mut self.frame);
                for (sum, bin) in self.sum.iter_mut().zip(&self.frame) {
                    *sum += f64::from(bin.norm_sqr());
                }
                self.frames += 1;
                if self.frames == self.average {
                    self.measure();
                    self.sum.fill(0.0);
                    self.frames = 0;
                }
            }
        }
        self.clock += block.samples.len() as f64 / self.rate;
    }

    /// The bins from `low` to `high` around the centre, Hz. Those of the
    /// middle are left out.
    fn bins(&self, low: f64, high: f64) -> impl Iterator<Item = usize> + '_ {
        let size = self.sum.len() as i64;
        let width = self.rate / size as f64;
        let of = move |hz: f64| (hz / width).round() as i64;
        (of(low)..=of(high))
            .filter(move |bin| (*bin as f64 * width).abs() > MIDDLE_HZ)
            .map(move |bin| bin.rem_euclid(size) as usize)
    }

    fn measure(&mut self) {
        let Some(center) = self.center_hz else {
            return;
        };
        let half = self.rate * USABLE / 2.0;
        // The median of all bins is the noise, while signals fill less than
        // half of them.
        let mut noise: Vec<f64> = self.bins(-half, half).map(|bin| self.sum[bin]).collect();
        if noise.is_empty() {
            return;
        }
        let mid = noise.len() / 2;
        let (_, median, _) = noise.select_nth_unstable_by(mid, f64::total_cmp);
        let k = self.average as f64;
        let mean = *median / (1.0 - 1.0 / (9.0 * k)).powi(3);
        if mean <= 0.0 {
            return;
        }
        let measured: Vec<Option<f64>> = self
            .ears
            .iter()
            .map(|ear| {
                let (low, high) = around(&ear.wanted)?;
                let at = ear.wanted.freq_hz - center;
                if at + low < -half || at + high > half {
                    return None;
                }
                let bins: Vec<f64> = self
                    .bins(at + low, at + high)
                    .map(|bin| self.sum[bin])
                    .collect();
                let power = bins.iter().sum::<f64>() / bins.len().max(1) as f64;
                // Of the signal alone, without the noise beside it.
                let over = (power / mean - 1.0).max(1e-3);
                Some(10.0 * over.log10())
            })
            .collect();
        let now = self.clock;
        for (ear, snr) in self.ears.iter_mut().zip(measured) {
            if let Some(snr) = snr {
                ear.heard.push_back((now, snr));
            }
        }
    }

    /// What was heard at each station in the last seconds. One that the
    /// capture does not hold, or that was not measured yet, is left out.
    pub fn found(&mut self) -> Vec<Found> {
        let from = self.clock - KEPT_S;
        let range = self.range();
        let mut found = Vec::new();
        for ear in &mut self.ears {
            while ear.heard.front().is_some_and(|(at, _)| *at < from) {
                ear.heard.pop_front();
            }
            let inside = range.is_some_and(|(l, h)| (l..=h).contains(&ear.wanted.freq_hz));
            if ear.heard.is_empty() || !inside {
                continue;
            }
            let best = ear.heard.iter().map(|(_, snr)| *snr);
            let best = best.fold(f64::NEG_INFINITY, f64::max);
            found.push(Found {
                wanted: ear.wanted.clone(),
                snr_db: (best >= OPEN_DB).then_some(best),
            });
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;
    const CENTER: f64 = 14_050_000.0;

    /// Blocks of noise with carriers at these offsets, each on for the first
    /// `on` seconds.
    fn blocks(seconds: f64, epoch: usize, tones: &[(f64, f64, f64)]) -> Vec<Block> {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut noise = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f64 / f64::from(1 << 24) - 0.5
        };
        let count = (seconds * RATE) as usize;
        let samples: Vec<[f32; 2]> = (0..count)
            .map(|n| {
                let t = n as f64 / RATE;
                let mut s = [0.05 * noise(), 0.05 * noise()];
                for (hz, level, on) in tones {
                    if t < *on {
                        let a = std::f64::consts::TAU * hz * t;
                        s[0] += level * a.cos();
                        s[1] += level * a.sin();
                    }
                }
                [s[0] as f32, s[1] as f32]
            })
            .collect();
        samples
            .chunks(960)
            .enumerate()
            .map(|(i, part)| Block {
                epoch,
                start_sample: i as u64 * 960,
                center_hz: Some(CENTER),
                sample_rate: RATE,
                utc_ns: None,
                gain_db: None,
                discontinuity: false,
                clipped: 0,
                samples: part.to_vec(),
            })
            .collect()
    }

    fn wanted(offset: f64, mode: &str) -> Wanted {
        Wanted {
            freq_hz: CENTER + offset,
            mode: mode.into(),
        }
    }

    fn snrs(hunt: &mut Hunt) -> Vec<(i64, bool)> {
        let found = hunt.found();
        let of = |f: &Found| ((f.wanted.freq_hz - CENTER) as i64, f.snr_db.is_some());
        found.iter().map(of).collect()
    }

    #[test]
    fn stations_with_a_signal_are_told_from_silent_ones() {
        let mut hunt = Hunt::new(RATE).unwrap();
        hunt.want(vec![
            wanted(5_000.0, "CW"),
            wanted(-8_000.0, "CW"),
            // The carrier at 5 kHz is not in this sideband, but one is.
            wanted(10_000.0, "SSB"),
            wanted(12_800.0, "SSB"),
            wanted(4_000.0, "FT8"),
            wanted(40_000.0, "CW"),
        ]);
        assert!(hunt.found().is_empty(), "nothing was measured yet");
        // 5,100 is 100 Hz off, as spots are.
        for block in blocks(3.0, 0, &[(5_100.0, 0.02, 9.0), (11_000.0, 0.02, 9.0)]) {
            hunt.push(&block);
        }
        let found = [
            (5_000, true),
            (-8_000, false),
            (10_000, true),
            (12_800, false),
        ];
        assert_eq!(snrs(&mut hunt), found);
        let snr = hunt.found()[0].snr_db.unwrap();
        // 0.02² over the noise of 500 Hz: 0.05²/12 for each part, over 48 kHz.
        let real = 10.0 * (4e-4 / (2.0 * 0.0025 / 12.0 * 500.0 / RATE)).log10();
        assert!((snr - real).abs() < 1.5, "{snr} {real}");
    }

    #[test]
    fn noise_alone_is_never_a_signal() {
        let mut hunt = Hunt::new(RATE).unwrap();
        let every = (-40..40).map(|k| wanted(f64::from(k) * 500.0, "CW"));
        hunt.want(every.collect());
        for block in blocks(20.0, 0, &[]) {
            hunt.push(&block);
        }
        let found = hunt.found();
        assert!(found.len() > 70 && found.iter().all(|f| f.snr_db.is_none()));
    }

    #[test]
    fn a_pause_is_no_silence_and_a_station_that_left_is_one() {
        let mut hunt = Hunt::new(RATE).unwrap();
        hunt.want(vec![wanted(5_000.0, "CW")]);
        let all = blocks(16.0, 0, &[(5_000.0, 0.02, 2.0)]);
        for (i, block) in all.iter().enumerate() {
            hunt.push(block);
            // The same list again forgets nothing.
            hunt.want(vec![wanted(5_000.0, "CW")]);
            let heard = snrs(&mut hunt);
            match (i + 1) as f64 * 0.02 {
                t if (0.5..11.5).contains(&t) => assert_eq!(heard, [(5_000, true)], "{t}"),
                t if t > 12.5 => assert_eq!(heard, [(5_000, false)], "{t}"),
                _ => {}
            }
        }
    }

    #[test]
    fn the_sideband_follows_the_band_and_the_middle_is_left_out() {
        let at = |freq_hz, mode: &str| {
            let mode = mode.into();
            around(&Wanted { freq_hz, mode }).unwrap().0
        };
        assert!(at(7.2e6, "SSB") < 0.0 && at(14.2e6, "SSB") > 0.0 && at(5.36e6, "ssb") > 0.0);
        assert!(at(7.2e6, "USB") > 0.0);
        // What a receiver makes itself in the middle is no station.
        let mut hunt = Hunt::new(RATE).unwrap();
        hunt.want(vec![wanted(0.0, "CW")]);
        for block in blocks(2.0, 0, &[(0.0, 0.1, 9.0)]) {
            hunt.push(&block);
        }
        assert_eq!(snrs(&mut hunt), [(0, false)]);
        assert!(Hunt::new(0.0).is_none() && Hunt::new(f64::NAN).is_none());
    }
}
