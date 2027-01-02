//! Finds PSK31, QPSK31 and their faster forms in a passband and reads each
//! signal.
//!
//! An averaged spectrum shows where something about as wide as a PSK signal
//! stands above the noise. There, the phase from one symbol to the next is
//! measured over the last few seconds: PSK keeps to two or four angles at a
//! steady level and little else does. What passes is read in full, and a signal is believed
//! only when its codes are characters and they look like words. Each signal gets its own
//! [`PskDecoder`], started from the same few seconds, so its first words are
//! kept.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeError, SampleRate};
use fathomdigital_dsp::Spectrum;

use crate::psk::{symbols, PskConfig, PskDecoder, PskSpeed};
use crate::rtty_find::{Decimator, Found};

/// Audio kept for looking back.
const WINDOW_SECONDS: f64 = 8.0;
/// How often the passband is searched.
const SEARCH_SECONDS: f64 = 2.0;
/// A signal is dropped after this long without its carrier. Longer than the
/// window, so text is not printed twice when the signal comes back.
const LOST_SECONDS: f64 = 10.0;
/// Audio is brought down to between one and two times this rate.
const WORK_HZ: u32 = 8_000;
/// Length of one spectrum, in samples at the working rate.
const FFT_LEN: usize = 4096;
/// Lowest carrier looked for.
const LOW_HZ: f64 = 150.0;
/// Width of a signal in symbols a second, near enough.
const WIDTH: f64 = 1.2;
/// How far a signal must stand above the noise in its own width.
const ABOVE_NOISE: f64 = 2.0;
/// Places tried at each speed in one search, strongest first.
const MOST_PLACES: usize = 16;
/// Most of a wide signal's power that its strongest tenth may hold. Keyed
/// carriers inside its width hold nearly all of theirs in a few lines.
const MOST_IN_LINES: f64 = 0.6;
/// Symbols the phase is measured over.
const MEASURED: usize = 96;
/// How well the phase must keep to two angles, or to four.
const TWO_PHASES: f64 = 0.55;
const FOUR_PHASES: f64 = 0.38;
/// Share of the fit its level allows that a signal must reach. Tones that
/// happen to turn by the right angles fit worse than their level.
const LEAST_FIT: f64 = 0.65;
/// How much the level may vary. See [`steady`]. Signals 8 dB below the noise
/// measure up to 1.24, and Morse and RTTY 1.33 and more.
const MOST_UNSTEADY: f64 = 1.28;
/// Every angle must be used once in this many symbols, on average.
const LEAST_SHARE: usize = 16;
/// Characters needed before a signal is believed.
const LEAST_CHARACTERS: u32 = 6;
/// Signals followed at once.
const MOST_SIGNALS: usize = 32;

/// A PSK signal that was found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PskSignal {
    /// How to read it. `centre_hz` is where its carrier was.
    pub config: PskConfig,
    /// About how far it stood above the noise in 2500 Hz.
    pub snr_db: f32,
}

struct Track {
    id: u32,
    config: PskConfig,
    decoder: PskDecoder,
    /// Working samples since the signal was last there.
    quiet: usize,
}

impl Track {
    fn carrier_hz(&self) -> f64 {
        self.decoder.carrier_hz().unwrap_or(self.config.centre_hz)
    }

    /// Whether a signal of `speed` at `centre_hz` would be this one.
    fn covers(&self, centre_hz: f64, speed: PskSpeed) -> bool {
        let apart = 0.4 * (self.config.speed.baud() + speed.baud());
        (self.carrier_hz() - centre_hz).abs() < apart
    }
}

/// Follows every PSK signal in the audio.
#[derive(Default)]
pub struct PskFinder {
    work: Option<Work>,
    tracks: Vec<Track>,
    last_id: u32,
}

/// State for one sample rate.
struct Work {
    input: SampleRate,
    rate: SampleRate,
    decimate: Decimator,
    window: VecDeque<f32>,
    keep: usize,
    since_search: usize,
    spectrum: Spectrum,
}

impl PskFinder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Read `samples`. A change of rate starts over.
    ///
    /// # Errors
    ///
    /// [`ModeError::Invalid`] when the rate is too low for voice audio.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Found<PskSignal>>,
    ) -> Result<(), ModeError> {
        if self.work.as_ref().is_none_or(|work| work.input != rate) {
            self.reset(out);
            self.work = Some(Work::new(rate)?);
        }
        let Some(work) = &mut self.work else {
            return Ok(());
        };
        let search_every = (SEARCH_SECONDS * f64::from(work.rate.hz())) as usize;
        let mut low = Vec::new();
        work.decimate.push(samples, &mut low);
        let mut rest = low.as_slice();
        while !rest.is_empty() {
            let (now, later) = rest.split_at(rest.len().min(search_every - work.since_search));
            rest = later;
            read(&mut self.tracks, now, work.rate, out)?;
            work.window.extend(now);
            let over = work.window.len().saturating_sub(work.keep);
            work.window.drain(..over);
            work.since_search += now.len();
            if work.since_search == search_every {
                work.since_search = 0;
                search(work, &mut self.tracks, &mut self.last_id, out)?;
            }
        }
        Ok(())
    }

    /// The audio has ended: look once more at what is left.
    ///
    /// # Errors
    ///
    /// As [`PskFinder::push`].
    pub fn finish(&mut self, out: &mut Vec<Found<PskSignal>>) -> Result<(), ModeError> {
        match &mut self.work {
            Some(work) => search(work, &mut self.tracks, &mut self.last_id, out),
            None => Ok(()),
        }
    }

    /// Forget every signal, as after a retune.
    pub fn reset(&mut self, out: &mut Vec<Found<PskSignal>>) {
        let gone = self.tracks.drain(..);
        out.extend(gone.map(|track| Found::Lost { id: track.id }));
        self.work = None;
    }
}

impl Work {
    fn new(input: SampleRate) -> Result<Self, ModeError> {
        let factor = (input.hz() / WORK_HZ).max(1);
        let rate = SampleRate::new(input.hz() / factor)
            .filter(|rate| rate.hz() >= WORK_HZ)
            .ok_or(ModeError::Invalid(
                "the sample rate is too low to look for PSK",
            ))?;
        Ok(Self {
            input,
            rate,
            decimate: Decimator::new(factor as usize),
            window: VecDeque::new(),
            keep: (WINDOW_SECONDS * f64::from(rate.hz())) as usize,
            since_search: 0,
            spectrum: Spectrum::new(FFT_LEN)
                .map_err(|_| ModeError::Invalid("the spectrum length is not valid"))?,
        })
    }
}

/// Pass audio to every signal, and drop those that have gone.
fn read(
    tracks: &mut Vec<Track>,
    samples: &[f32],
    rate: SampleRate,
    out: &mut Vec<Found<PskSignal>>,
) -> Result<(), ModeError> {
    let lost = (LOST_SECONDS * f64::from(rate.hz())) as usize;
    let mut events: Vec<DecodeEvent> = Vec::new();
    for track in tracks.iter_mut() {
        events.clear();
        track.decoder.push_samples(samples, rate, &mut events)?;
        if track.decoder.carrier_hz().is_none() {
            track.quiet += samples.len();
        } else {
            track.quiet = 0;
        }
        if !events.is_empty() {
            out.push(Found::Text {
                id: track.id,
                text: events.iter().map(|event| event.text.as_str()).collect(),
            });
        }
    }
    tracks.retain(|track| {
        let here = track.quiet < lost;
        if !here {
            out.push(Found::Lost { id: track.id });
        }
        here
    });
    Ok(())
}

/// Look for signals that are not followed yet, and start on them.
fn search(
    work: &mut Work,
    tracks: &mut Vec<Track>,
    last_id: &mut u32,
    out: &mut Vec<Found<PskSignal>>,
) -> Result<(), ModeError> {
    let samples: &[f32] = work.window.make_contiguous();
    let band = Band::new(&mut work.spectrum, samples, work.rate);
    let mut best: Vec<(f64, PskSignal)> = Vec::new();
    for speed in PskSpeed::ALL {
        for centre_hz in band.places(speed) {
            if tracks.iter().any(|track| track.covers(centre_hz, speed)) {
                continue;
            }
            let here = PskConfig {
                centre_hz,
                ..PskConfig::new(speed, false)
            };
            for config in likely(&here, band.snr_db(&here), samples, work.rate) {
                if let Some((score, centre_hz)) = trial(config, samples, work.rate)? {
                    let config = PskConfig {
                        centre_hz,
                        ..config
                    };
                    let snr_db = band.snr_db(&config);
                    best.push((score, PskSignal { config, snr_db }));
                }
            }
        }
    }
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, signal) in best {
        if tracks.len() == MOST_SIGNALS {
            break;
        }
        let config = signal.config;
        if tracks
            .iter()
            .any(|track| track.covers(config.centre_hz, config.speed))
        {
            continue;
        }
        *last_id += 1;
        let id = *last_id;
        out.push(Found::Signal { id, config: signal });
        let mut track = vec![Track {
            id,
            config,
            decoder: PskDecoder::new(config),
            quiet: 0,
        }];
        read(&mut track, samples, work.rate, out)?;
        tracks.append(&mut track);
    }
    Ok(())
}

/// Power across the audio.
struct Band {
    /// Sum over all of `blocks`.
    power: Vec<f64>,
    /// Half a second each.
    blocks: Vec<Vec<f32>>,
    bin_hz: f64,
    floor: f64,
}

impl Band {
    fn new(spectrum: &mut Spectrum, samples: &[f32], rate: SampleRate) -> Self {
        let mut power = vec![0.0_f64; spectrum.bin_count()];
        let mut blocks = Vec::new();
        for block in samples.windows(FFT_LEN).step_by(FFT_LEN / 2) {
            let mut bins = vec![0.0_f32; spectrum.bin_count()];
            if spectrum.power(block, &mut bins).is_ok() {
                for (sum, bin) in power.iter_mut().zip(&bins) {
                    *sum += f64::from(*bin);
                }
                blocks.push(bins);
            }
        }
        // Neighbours together, so one lucky quiet bin does not set the floor.
        let mut sorted: Vec<f64> = power
            .chunks(8)
            .map(|near| near.iter().sum::<f64>() / near.len() as f64)
            .collect();
        sorted.sort_unstable_by(f64::total_cmp);
        Self {
            // Signals fill part of the band, so the quiet part sets the floor.
            floor: sorted[sorted.len() / 4].max(f64::MIN_POSITIVE),
            bin_hz: f64::from(rate.hz()) / FFT_LEN as f64,
            power,
            blocks,
        }
    }

    /// Bins on each side of its carrier that a signal of `speed` fills.
    fn half(&self, speed: PskSpeed) -> usize {
        (WIDTH * speed.baud() / 2.0 / self.bin_hz).round() as usize
    }

    /// Level of a signal over the noise in 2500 Hz, while it was there.
    fn snr_db(&self, config: &PskConfig) -> f32 {
        let half = self.half(config.speed);
        let centre = (config.centre_hz / self.bin_hz).round() as usize;
        let span = centre.saturating_sub(half)..(centre + half + 1).min(self.power.len());
        let mut levels: Vec<f64> = self
            .blocks
            .iter()
            .map(|bins| bins[span.clone()].iter().map(|bin| f64::from(*bin)).sum())
            .collect();
        levels.sort_unstable_by(f64::total_cmp);
        let Some(level) = levels.get(levels.len() * 3 / 4) else {
            return f32::NEG_INFINITY;
        };
        let floor = self.floor / self.blocks.len() as f64;
        let signal = (level / floor - span.len() as f64).max(0.1) * self.bin_hz;
        (10.0 * (signal / 2500.0).log10()) as f32
    }

    /// Whether the power around bin `k` is in a few narrow lines. The two
    /// lines of an idle signal are left out, and slow signals are too narrow
    /// to tell.
    fn in_lines(&self, k: usize, speed: PskSpeed) -> bool {
        if speed.baud() < 100.0 {
            return false;
        }
        let half = self.half(speed);
        let idle = (speed.baud() / 2.0 / self.bin_hz).round() as usize;
        let mut bins: Vec<f64> = (k - half..=k + half)
            .filter(|bin| bin.abs_diff(k).abs_diff(idle) > 4)
            .map(|bin| (self.power[bin] - self.floor).max(0.0))
            .collect();
        bins.sort_unstable_by(|a, b| b.total_cmp(a));
        let strongest: f64 = bins[..bins.len() / 10].iter().sum();
        strongest > MOST_IN_LINES * bins.iter().sum::<f64>()
    }

    /// Carriers a signal of `speed` could have, strongest first.
    fn places(&self, speed: PskSpeed) -> Vec<f64> {
        let half = self.half(speed);
        let low = ((LOW_HZ + speed.baud() / 2.0) / self.bin_hz) as usize;
        let high = (0.42 * FFT_LEN as f64) as usize;
        if low <= half || low >= high {
            return Vec::new();
        }
        let width = (2 * half + 1) as f64;
        let level: Vec<f64> = (low..high)
            .map(|k| self.power[k - half..=k + half].iter().sum::<f64>() / width / self.floor)
            .collect();
        let mut places: Vec<(usize, f64)> = level
            .iter()
            .enumerate()
            .filter(|(k, here)| {
                let near = &level[k.saturating_sub(half)..(k + half + 1).min(level.len())];
                **here >= ABOVE_NOISE && near.iter().all(|other| other <= *here)
            })
            .map(|(k, here)| (low + k, *here))
            .filter(|(k, _)| !self.in_lines(*k, speed))
            .collect();
        places.sort_by(|a, b| b.1.total_cmp(&a.1));
        places.truncate(MOST_PLACES);
        places
            .into_iter()
            .map(|(k, _)| k as f64 * self.bin_hz)
            .collect()
    }
}

/// Ways to read what is at `centre_hz`, judged by its phase alone.
fn likely(here: &PskConfig, snr_db: f32, samples: &[f32], rate: SampleRate) -> Vec<PskConfig> {
    let PskConfig {
        speed, centre_hz, ..
    } = *here;
    // Noise spreads the phase by the signal's energy in one symbol.
    let energy = 10_f64.powf(f64::from(snr_db) / 10.0) * 2500.0 / speed.baud();
    let least =
        |phases: f64, least: f64| least.max(LEAST_FIT * (-phases * phases / 2.0 / energy).exp());
    let (least_two, least_four) = (least(2.0, TWO_PHASES), least(4.0, FOUR_PHASES));
    let at = |centre_hz, quadrature, reverse| PskConfig {
        speed,
        quadrature,
        centre_hz,
        reverse,
    };
    let symbols = symbols(here, samples, rate);
    let (angles, powers): (Vec<f64>, Vec<f64>) = symbols.into_iter().unzip();
    // How well the phase keeps to `phases` angles in each stretch, and how
    // far off the carrier is there.
    let keeps = |phases: f64| -> Vec<(f64, f64)> {
        let turns: Vec<(f64, f64)> = angles.iter().map(|a| (a * phases).sin_cos()).collect();
        // A steady carrier keeps to one angle. A signal uses every one.
        let uses_all = |part: &[f64], turn: f64| {
            let mut used = [0; 4];
            for angle in part {
                let nearest = ((angle - turn) / TAU * phases).round() as i64;
                used[nearest.rem_euclid(phases as i64) as usize] += 1;
            }
            used[..phases as usize]
                .iter()
                .all(|count| count * LEAST_SHARE >= MEASURED)
        };
        turns
            .windows(MEASURED)
            .zip(angles.windows(MEASURED))
            .zip(powers.windows(MEASURED))
            .step_by(MEASURED / 4)
            .map(|((part, angles), powers)| {
                let (q, i) = part
                    .iter()
                    .fold((0.0, 0.0), |sum, turn| (sum.0 + turn.0, sum.1 + turn.1));
                let turn = f64::atan2(q, i) / phases;
                let fit = f64::hypot(i, q) / MEASURED as f64;
                let fit = if steady(powers) && uses_all(angles, turn) {
                    fit
                } else {
                    0.0
                };
                (fit, centre_hz + turn / TAU * speed.baud())
            })
            .collect()
    };
    let better = |a: &(f64, f64), b: &(f64, f64)| a.0.total_cmp(&b.0);
    let (two, four) = (keeps(2.0), keeps(4.0));
    let mut ways = Vec::new();
    if let Some((_, centre)) = two
        .iter()
        .copied()
        .filter(|(fit, _)| *fit >= least_two)
        .max_by(better)
    {
        ways.push(at(centre, false, false));
    }
    // Two angles are four as well, and QPSK idles on two. Its text does not.
    if let Some((_, centre)) = four
        .iter()
        .zip(&two)
        .filter(|(four, two)| four.0 >= least_four && two.0 < four.0)
        .map(|(four, _)| *four)
        .max_by(better)
    {
        // The angle repeats four times a turn, so the carrier may be a
        // quarter of the speed away.
        for step in [0.0, -0.25, 0.25] {
            for reverse in [false, true] {
                ways.push(at(centre + step * speed.baud(), true, reverse));
            }
        }
    }
    ways
}

/// Whether the level is about the same at every symbol, as it is in PSK. The
/// tones of Morse and RTTY come and go, and so does noise.
fn steady(powers: &[f64]) -> bool {
    let count = powers.len() as f64;
    let mean = powers.iter().sum::<f64>() / count;
    let square = powers.iter().map(|power| power * power).sum::<f64>() / count;
    // 1 when steady, 2 for noise, and more for something keyed.
    square < MOST_UNSTEADY * mean * mean
}

/// Read `samples` in full. How believable the text is, and where the carrier
/// ended up.
fn trial(
    config: PskConfig,
    samples: &[f32],
    rate: SampleRate,
) -> Result<Option<(f64, f64)>, ModeError> {
    let mut decoder = PskDecoder::new(config);
    let mut events = Vec::new();
    // The carrier may be too close to the edge for the decoder.
    if decoder.push_samples(samples, rate, &mut events).is_err() {
        return Ok(None);
    }
    let (good, bad) = decoder.codes();
    let Some(centre_hz) = events.last().and_then(|event| event.offset_hz) else {
        return Ok(None);
    };
    let text: String = events.iter().map(|event| event.text.as_str()).collect();
    let score = wordiness(&text) - 3.0 * f64::from(bad);
    let believed = good >= LEAST_CHARACTERS && score >= f64::from(LEAST_CHARACTERS);
    Ok(believed.then_some((score, f64::from(centre_hz))))
}

/// How much `text` looks like words. The shortest codes are a space and the
/// commonest letters, so a signal read at the wrong speed prints single
/// letters and runs of spaces. Tones keyed in another mode print the same few
/// letters over and over.
fn wordiness(text: &str) -> f64 {
    let mut letters: Vec<char> = text.chars().filter(|ch| !ch.is_whitespace()).collect();
    letters.sort_unstable();
    let mut counts: Vec<usize> = letters.chunk_by(|a, b| a == b).map(<[char]>::len).collect();
    counts.sort_unstable_by(|a, b| b.cmp(a));
    let most = counts.first().copied().unwrap_or(0);
    let four: usize = counts.iter().take(4).sum();
    let few = letters.len() >= 20 && four * 5 > letters.len() * 4;
    if few || most * 20 > letters.len() * 9 {
        return 0.0;
    }
    text.split([' ', '\n'])
        .map(|word| {
            let first = word.chars().next();
            let same = word.chars().all(|ch| Some(ch) == first);
            match word.chars().count() {
                0 => -1.0,
                1 => -1.5,
                count if same => -(count as f64),
                count => count as f64,
            }
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_told_from_scattered_letters() {
        assert!(wordiness("CQ de N0CALL k") > 6.0);
        assert!(wordiness("r r tu 73 sk") > 0.0);
        assert!(wordiness(" e e t  ee ie  e t") <= 0.0);
        assert!(wordiness("ooooneooo>nooono ooeooo") <= 0.0);
        assert!(wordiness("ooponpnopppp!pooooo oo!poIoo pnpnp") <= 0.0);
        assert!(wordiness("CQ CQ CQ CQ CQ CQ de N0CALL") > 6.0);
    }
}
