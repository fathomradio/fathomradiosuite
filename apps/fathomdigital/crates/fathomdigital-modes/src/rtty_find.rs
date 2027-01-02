//! Finds RTTY signals in a passband and reads each one.
//!
//! An averaged spectrum shows where two tones stand a usual shift apart. The
//! last few seconds are then read there at every speed and both ways round.
//! Only the right choice gives one character after another with a clean start
//! and stop, so that is what is measured. Each signal found gets its own
//! [`RttyDecoder`], started from the same few seconds, so its first words are
//! kept and what the wrong settings would print is never shown.

use std::collections::VecDeque;
use std::f64::consts::PI;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeError, SampleRate};
use fathomdigital_dsp::Spectrum;

use crate::rtty::{
    Frame, Levels, Receiver, RttyConfig, RttyDecoder, RttySpeed, CHARACTER_BITS, SQUELCH_CONTRAST,
};

/// Shifts looked for. 200 Hz is read as 170.
pub const SHIFTS_HZ: [f64; 3] = [170.0, 425.0, 850.0];
/// Audio kept for looking back.
const WINDOW_SECONDS: f64 = 8.0;
/// How often the passband is searched.
const SEARCH_SECONDS: f64 = 2.0;
/// A signal is dropped after this long without a character. Longer than the
/// window, so text is not printed twice when the signal comes back.
const LOST_SECONDS: f64 = 10.0;
/// Audio is brought down to between one and two times this rate.
const WORK_HZ: u32 = 8_000;
/// Length of one spectrum, in samples at the working rate.
const FFT_LEN: usize = 1024;
/// Lowest tone looked for.
const LOW_HZ: f64 = 200.0;
/// Two signals' tones are at least this far apart.
const APART_HZ: f64 = 60.0;
/// How far both tones together must stand above the noise.
const ABOVE_NOISE: f64 = 2.0;
/// Characters needed before a signal is believed.
const LEAST_CHARACTERS: u32 = 8;
/// Share of the time between the first and last character that good characters
/// must fill.
const LEAST_FILL: f64 = 0.6;
/// How much stronger each tone must be on than off.
const LEAST_SWING: f64 = 3.0;
/// Characters of silence that end a run.
const MOST_GAP: f64 = 4.0;
/// Signals followed at once.
const MOST_SIGNALS: usize = 16;

/// What a finder has to say. `C` describes a signal.
#[derive(Clone, Debug, PartialEq)]
pub enum Found<C = RttyConfig> {
    /// A signal was found, with these settings. `id` names it from now on.
    Signal { id: u32, config: C },
    /// Text from a signal.
    Text { id: u32, text: String },
    /// The signal has been gone for a while.
    Lost { id: u32 },
}

struct Track {
    id: u32,
    config: RttyConfig,
    decoder: RttyDecoder,
    /// Working samples since the last character.
    quiet: usize,
}

/// Follows every RTTY signal in the audio.
pub struct RttyFinder {
    work: Option<Work>,
    tracks: Vec<Track>,
    next_id: u32,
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

impl Default for RttyFinder {
    fn default() -> Self {
        Self::new()
    }
}

impl RttyFinder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            work: None,
            tracks: Vec::new(),
            next_id: 1,
        }
    }

    /// Read `samples`. A change of rate starts over.
    ///
    /// # Errors
    ///
    /// [`ModeError::Invalid`] when the rate is too low for the usual tones.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Found>,
    ) -> Result<(), ModeError> {
        if self.work.as_ref().is_none_or(|work| work.input != rate) {
            self.reset(out);
            self.work = Some(Work::new(rate)?);
        }
        let Some(work) = &mut self.work else {
            return Ok(());
        };
        let search_every = (SEARCH_SECONDS * f64::from(work.rate.hz())) as usize;
        let mut low = Vec::with_capacity(samples.len() / work.decimate.factor + 1);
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
                search(work, &mut self.tracks, &mut self.next_id, out)?;
            }
        }
        Ok(())
    }

    /// The audio has ended: look once more at what is left.
    ///
    /// # Errors
    ///
    /// As [`RttyFinder::push`].
    pub fn finish(&mut self, out: &mut Vec<Found>) -> Result<(), ModeError> {
        match &mut self.work {
            Some(work) => search(work, &mut self.tracks, &mut self.next_id, out),
            None => Ok(()),
        }
    }

    /// Forget every signal, as after a retune.
    pub fn reset(&mut self, out: &mut Vec<Found>) {
        out.extend(
            self.tracks
                .drain(..)
                .map(|track| Found::Lost { id: track.id }),
        );
        self.work = None;
    }
}

impl Work {
    fn new(input: SampleRate) -> Result<Self, ModeError> {
        let factor = (input.hz() / WORK_HZ).max(1);
        let rate = SampleRate::new(input.hz() / factor)
            .filter(|rate| rate.hz() >= WORK_HZ / 2)
            .ok_or(ModeError::Invalid(
                "the sample rate is too low to look for RTTY",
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
    out: &mut Vec<Found>,
) -> Result<(), ModeError> {
    let lost = (LOST_SECONDS * f64::from(rate.hz())) as usize;
    let mut events: Vec<DecodeEvent> = Vec::new();
    for track in tracks.iter_mut() {
        events.clear();
        track.decoder.push_samples(samples, rate, &mut events)?;
        if events.is_empty() {
            track.quiet += samples.len();
        } else {
            track.quiet = 0;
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
    next_id: &mut u32,
    out: &mut Vec<Found>,
) -> Result<(), ModeError> {
    let samples: &[f32] = work.window.make_contiguous();
    let mut best: Vec<(f64, usize, RttyConfig)> = Vec::new();
    for (centre_hz, shift_hz) in tone_pairs(&mut work.spectrum, samples, work.rate) {
        let here = RttyConfig {
            shift_hz,
            centre_hz,
            ..RttyConfig::new(RttySpeed::Baud45)
        };
        if tracks
            .iter()
            .any(|track| share_a_tone(&track.config, &here))
        {
            continue;
        }
        for speed in RttySpeed::ALL {
            for reverse in [false, true] {
                let config = RttyConfig {
                    speed,
                    reverse,
                    ..here
                };
                if let Some((score, start)) = framing(&config, samples, work.rate) {
                    best.push((score, start, config));
                }
            }
        }
    }
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, start, config) in best {
        if tracks.len() == MOST_SIGNALS {
            break;
        }
        // A tone belongs to one signal: the one that frames best with it.
        if tracks
            .iter()
            .any(|track| share_a_tone(&track.config, &config))
        {
            continue;
        }
        let id = *next_id;
        *next_id += 1;
        out.push(Found::Signal { id, config });
        let mut track = [Track {
            id,
            config,
            decoder: RttyDecoder::new(config),
            quiet: 0,
        }]
        .into();
        read(&mut track, &samples[start..], work.rate, out)?;
        tracks.append(&mut track);
    }
    Ok(())
}

fn share_a_tone(a: &RttyConfig, b: &RttyConfig) -> bool {
    let ((a1, a2), (b1, b2)) = (a.tones(), b.tones());
    [(a1, b1), (a1, b2), (a2, b1), (a2, b2)]
        .iter()
        .any(|(x, y)| (x - y).abs() < APART_HZ)
}

/// Characters that followed one another.
#[derive(Default)]
struct Run {
    good: u32,
    broken: u32,
    contrast: f64,
    levels: Levels,
    /// Samples at the end of the first and last good character.
    first: usize,
    last: usize,
}

impl Run {
    /// The share of the time good characters fill, less what broke, weighed
    /// by how clearly one tone or the other was on. None when it does not
    /// look like a signal.
    fn score(&self, character: f64) -> Option<f64> {
        if self.good < LEAST_CHARACTERS
            || self.broken * 3 > self.good
            || !self.levels.both_keyed(LEAST_SWING)
        {
            return None;
        }
        let good = f64::from(self.good);
        let fill = good / ((self.last - self.first) as f64 / character + 1.0);
        let kept = good / f64::from(self.good + self.broken);
        (fill >= LEAST_FILL).then_some(fill * kept * self.contrast / good)
    }
}

/// How well `config` reads `samples`, and where the reading starts.
fn framing(config: &RttyConfig, samples: &[f32], rate: SampleRate) -> Option<(f64, usize)> {
    let mut receiver = Receiver::new(config, rate);
    let character = CHARACTER_BITS * f64::from(rate.hz()) / config.speed.baud();
    let gap = (MOST_GAP * character) as usize;
    let mut run = Run::default();
    let mut best: Option<(f64, usize)> = None;
    let mut close = |run: &mut Run| {
        let run = std::mem::take(run);
        if let Some(score) = run.score(character) {
            if best.is_none_or(|(other, _)| score > other) {
                // The character before the first, and time to settle.
                let start = run.first.saturating_sub((1.3 * character) as usize);
                best = Some((score, start));
            }
        }
    };
    for (n, &sample) in samples.iter().enumerate() {
        let Some(frame) = receiver.push(sample) else {
            continue;
        };
        if run.good > 0 && n - run.last > gap {
            close(&mut run);
        }
        match frame {
            Frame::Code {
                contrast,
                levels,
                rested,
                ..
            } if contrast >= SQUELCH_CONTRAST && (rested || run.good > 0) => {
                if run.good == 0 {
                    run.first = n;
                }
                run.last = n;
                run.good += 1;
                run.contrast += contrast;
                run.levels.add(&levels);
            }
            // A character or two made of noise is not the start of a signal.
            _ if run.good < 3 => run = Run::default(),
            _ => run.broken += 1,
        }
    }
    close(&mut run);
    best
}

/// Where two tones stand a usual shift apart: centre and shift in hertz.
fn tone_pairs(spectrum: &mut Spectrum, samples: &[f32], rate: SampleRate) -> Vec<(f64, f64)> {
    let mut average = vec![0.0_f64; spectrum.bin_count()];
    let mut power = vec![0.0_f32; spectrum.bin_count()];
    for start in (0..=samples.len().saturating_sub(FFT_LEN)).step_by(FFT_LEN / 2) {
        let Some(block) = samples.get(start..start + FFT_LEN) else {
            break;
        };
        if spectrum.power(block, &mut power).is_ok() {
            for (sum, bin) in average.iter_mut().zip(&power) {
                *sum += f64::from(*bin);
            }
        }
    }
    let bin_hz = f64::from(rate.hz()) / FFT_LEN as f64;
    // A keyed tone is spread over about its speed in hertz.
    let half = (25.0 / bin_hz).round() as usize;
    let smooth: Vec<f64> = (0..average.len())
        .map(|k| {
            let near = &average[k.saturating_sub(half)..(k + half + 1).min(average.len())];
            near.iter().sum::<f64>() / near.len() as f64
        })
        .collect();
    let mut sorted = smooth.clone();
    sorted.sort_unstable_by(f64::total_cmp);
    // Signals fill part of the band, so the quiet part sets the floor.
    let floor = sorted[sorted.len() / 4].max(f64::MIN_POSITIVE);
    let low = (LOW_HZ / bin_hz) as usize;
    let high = (0.44 * FFT_LEN as f64) as usize;
    let apart = (APART_HZ / bin_hz).round() as usize;
    let mut pairs = Vec::new();
    for shift_hz in SHIFTS_HZ {
        let shift = (shift_hz / bin_hz).round() as usize;
        if low + shift >= high {
            continue;
        }
        // Both tones have to be there, though one may have faded.
        let both: Vec<f64> = (low..high - shift)
            .map(|k| (smooth[k] * smooth[k + shift]).sqrt() / floor)
            .collect();
        for (k, &level) in both.iter().enumerate() {
            let near = &both[k.saturating_sub(apart)..(k + apart + 1).min(both.len())];
            if level >= ABOVE_NOISE && near.iter().all(|other| *other <= level) {
                let centre = (low + k) as f64 * bin_hz + shift_hz / 2.0;
                pairs.push((centre, shift_hz));
            }
        }
    }
    pairs
}

/// Low-pass filter that keeps one sample in `factor`.
pub(crate) struct Decimator {
    pub(crate) factor: usize,
    taps: Vec<f32>,
    history: VecDeque<f32>,
    until_next: usize,
}

impl Decimator {
    pub(crate) fn new(factor: usize) -> Self {
        let length = if factor == 1 { 1 } else { 24 * factor + 1 };
        let middle = (length - 1) as f64 / 2.0;
        // Cut just under the new half rate, with a Hann window.
        let cut = 0.45 / factor as f64;
        let mut taps: Vec<f64> = (0..length)
            .map(|n| {
                let x = n as f64 - middle;
                let ideal = if x == 0.0 {
                    2.0 * cut
                } else {
                    (2.0 * PI * cut * x).sin() / (PI * x)
                };
                ideal * (0.5 + 0.5 * (PI * x / (middle + 1.0)).cos())
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|tap| *tap /= sum);
        Self {
            factor,
            taps: taps.into_iter().map(|tap| tap as f32).collect(),
            history: std::iter::repeat_n(0.0, length).collect(),
            until_next: factor,
        }
    }

    pub(crate) fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        for &sample in samples {
            let sample = if sample.is_finite() { sample } else { 0.0 };
            self.history.pop_front();
            self.history.push_back(sample);
            self.until_next -= 1;
            if self.until_next == 0 {
                self.until_next = self.factor;
                out.push(
                    self.history
                        .iter()
                        .zip(&self.taps)
                        .map(|(sample, tap)| sample * tap)
                        .sum(),
                );
            }
        }
    }
}
