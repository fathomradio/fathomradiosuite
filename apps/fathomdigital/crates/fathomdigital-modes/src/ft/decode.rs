//! Every signal in one period.
//!
//! The steps are those of section 6 of the QEX article: look for the known
//! tones, line each candidate up in time and frequency, turn groups of one to
//! four tones into soft bits, correct them, take what was read out of the
//! audio, and look again. How each step is done is this program's own.

use std::f64::consts::TAU;

use fathomdigital_core::SampleRate;
use fathomdigital_dsp::{map_parallel, Complex32, Transform, Transforms};

use super::code::{Decoder, CODE_BITS};
use super::js8::{self, Joiner};
use super::known::{Expected, Known};
use super::message::{calls_in, unpack, CallBook, MESSAGE_BITS};
use super::wave::{shape, tones, FtMode, GROUP};

/// Rate everything is worked out at. The samples are complex, so this holds
/// audio up to 12 kHz.
const RATE: f64 = 12_000.0;
/// Samples to a tone after a candidate is brought down to 0 Hz.
const SLOW: usize = 32;
/// Lowest and highest place of a signal's lowest tone, unless told otherwise.
const USUAL_HZ: (f64, f64) = (100.0, 3_500.0);
const USUAL_WIDTH_HZ: f64 = USUAL_HZ.1 - USUAL_HZ.0;

/// How hard to look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Depth {
    /// One look, for a slow computer.
    Fast,
    #[default]
    Normal,
    /// Takes several times as long, for the weakest signals.
    Deep,
}

impl Depth {
    /// `fast`, `normal` or `deep`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "fast" => Some(Self::Fast),
            "normal" => Some(Self::Normal),
            "deep" => Some(Self::Deep),
            _ => None,
        }
    }

    fn looks(self) -> usize {
        match self {
            Self::Fast => 1,
            Self::Normal => 3,
            Self::Deep => 4,
        }
    }

    fn candidates(self) -> usize {
        match self {
            Self::Fast => 120,
            Self::Normal => 250,
            Self::Deep => 400,
        }
    }

    /// How to look at the whole range.
    fn look(self, mode: FtMode, from_hz: f64, to_hz: f64) -> Look {
        Look {
            from_hz,
            to_hz,
            // As many for each hertz, however wide.
            candidates: (self.candidates() as f64 * ((to_hz - from_hz) / USUAL_WIDTH_HZ).max(1.0))
                as usize,
            lags: 2,
            least_score: LEAST_SCORE,
            least_known: least_known(mode),
            flips: self.flips(mode),
            extra: if self == Self::Fast {
                Extra::None
            } else {
                Extra::Band
            },
        }
    }

    /// Bits changed at once by ordered statistics. None at all without it.
    /// Three take FT4 longer than its short period allows a slow computer.
    /// The check sum of JS8 is too short for it: noise would pass too often.
    fn flips(self, mode: FtMode) -> Option<usize> {
        match self {
            _ if mode.is_js8() => None,
            Self::Fast => None,
            Self::Normal => Some(2),
            Self::Deep if mode == FtMode::Ft8 => Some(3),
            Self::Deep => Some(2),
        }
    }
}

/// One message that was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Decode {
    pub text: String,
    /// The 77 bits it came as.
    pub bits: u128,
    /// Signal to noise in 2500 Hz.
    pub snr_db: f32,
    /// How much later than usual it started, in seconds.
    pub dt_s: f32,
    /// Its lowest tone, in audio hertz.
    pub freq_hz: f32,
    /// How much its frequency rose from start to end, in hertz, in modes slow
    /// enough to tell. `None` in FT8 and FT4.
    pub drift_hz: Option<f32>,
    /// How clearly the tones stand out, from 0 to 1. A low number is a weak
    /// signal that could be a mistake.
    pub quality: f32,
    /// Read only after stronger signals were taken out of the audio.
    pub subtracted: bool,
    /// Correction alone did not do. The least certain bits were tried out, by
    /// ordered statistics.
    pub guessed: bool,
    /// Read only by the closer look at the chosen place.
    pub focused: bool,
    /// Part of it was assumed, from what is known of the contact.
    pub assumed: bool,
    /// Read only by adding an earlier period to this one.
    pub combined: bool,
}

/// One search, and what it is content with.
#[derive(Clone, Copy, Debug)]
struct Look {
    from_hz: f64,
    to_hz: f64,
    candidates: usize,
    /// Times to try at one frequency.
    lags: usize,
    least_score: f32,
    least_known: f32,
    flips: Option<usize>,
    extra: Extra,
}

/// What to try with a candidate that is not read by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extra {
    None,
    /// Anywhere: earlier periods, and that it is for the operator.
    Band,
    /// At the chosen place: all that is known, and earlier periods.
    Place,
}

/// A place where a signal may be.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    base_hz: f64,
    start_s: f64,
}

/// A candidate that was read.
#[derive(Clone, Copy, Debug)]
struct Read {
    message: u128,
    base_hz: f64,
    start_s: f64,
    quality: f32,
    guessed: bool,
    assumed: bool,
    combined: bool,
}

/// A candidate that was not read, kept for the next period.
#[derive(Clone, Debug)]
struct Unread {
    base_hz: f64,
    start_s: f64,
    /// How much its known tones stand out.
    known: f32,
    soft: Vec<[f32; CODE_BITS]>,
}

/// What was not read at the chosen place in one period.
#[derive(Clone, Debug)]
struct Earlier {
    /// Number of the period since 1970.
    period: i64,
    unread: Vec<Unread>,
}

/// Reads whole periods of one mode.
pub struct PeriodDecoder {
    mode: FtMode,
    depth: Depth,
    from_hz: f64,
    to_hz: f64,
    focus_hz: Option<f64>,
    known: Vec<Known>,
    /// The period that is read, by number since 1970.
    period: Option<i64>,
    earlier: Vec<Earlier>,
    plans: Transforms,
    code: Decoder,
    /// Puts the frames of JS8 together.
    joiner: Option<Joiner>,
}

impl PeriodDecoder {
    #[must_use]
    pub fn new(mode: FtMode) -> Self {
        Self {
            mode,
            depth: Depth::default(),
            from_hz: USUAL_HZ.0,
            to_hz: USUAL_HZ.1,
            focus_hz: None,
            known: Vec::new(),
            period: None,
            earlier: Vec::new(),
            plans: Transforms::default(),
            code: Decoder::new(mode.code()),
            joiner: mode.is_js8().then(|| Joiner::new(mode)),
        }
    }

    #[must_use]
    pub fn mode(&self) -> FtMode {
        self.mode
    }

    pub fn set_depth(&mut self, depth: Depth) {
        self.depth = depth;
    }

    /// Look only for signals whose lowest tone is in this range.
    pub fn set_range(&mut self, from_hz: f64, to_hz: f64) {
        self.from_hz = from_hz.clamp(0.0, 11_000.0);
        self.to_hz = to_hz.clamp(self.from_hz, 11_000.0);
    }

    /// Look for signals up to `hz`, and never less far than usual.
    pub fn set_top(&mut self, hz: f64) {
        self.set_range(self.from_hz, hz.max(USUAL_HZ.1));
    }

    /// Look closer at signals whose lowest tone is within [`FOCUS_HZ`] of this,
    /// once everything else is done.
    pub fn set_focus(&mut self, hz: Option<f64>) {
        self.focus_hz = hz.filter(|hz| (0.0..=11_000.0).contains(hz));
    }

    /// What a message at the chosen place is expected to hold.
    pub fn expect(&mut self, expected: &Expected) {
        self.known = if self.mode.is_js8() {
            Vec::new()
        } else {
            expected.known()
        };
    }

    /// When the period that is read next started, in milliseconds since 1970.
    /// Without it no earlier period is added to it.
    pub fn set_start(&mut self, start_ms: Option<i64>) {
        self.period = start_ms.map(|ms| ms.div_euclid(i64::from(self.mode.period_ms())));
    }

    /// Samples at [`RATE`] in the piece of audio that is worked on. It is a
    /// little longer than a period.
    fn len(&self) -> usize {
        match self.mode {
            FtMode::Ft8 | FtMode::Js8Normal => 192_000,
            FtMode::Ft4 => 96_768,
            FtMode::Js8Slow => 368_640,
            FtMode::Js8Fast => 132_000,
            FtMode::Js8Turbo => 78_000,
        }
    }

    fn symbol(&self) -> usize {
        (self.mode.symbol_s() * RATE).round() as usize
    }

    /// Read the messages in `audio`, whose first sample is the start of a
    /// period. It may be shorter than one. Calls read are added to `calls`.
    pub fn decode(&mut self, audio: &[f32], rate: SampleRate, calls: &mut CallBook) -> Vec<Decode> {
        let (mut left, noise) = self.prepare(audio, rate);
        // Each with its strength, and with the number of the look.
        let mut found: Vec<(Read, f32, usize)> = Vec::new();
        let mut powers: Vec<(f64, f32)> = Vec::new();
        let looks = self.depth.looks();
        let whole = self.depth.look(self.mode, self.from_hz, self.to_hz);
        let focus = self.focus_hz.map(|hz| self.focus(hz));
        let mut unread = Vec::new();
        let mut enough = false;
        for number in 0..looks + 2 {
            // The last two are for the chosen place, the second of them after
            // what the first one read is gone.
            let look = match focus {
                _ if number < looks && enough => continue,
                // Nothing is guessed before the strong signals are gone, which
                // can pass for others at places near them.
                _ if number == 0 => Look {
                    flips: None,
                    extra: Extra::None,
                    ..whole
                },
                _ if number < looks => whole,
                Some(look) if number == looks || !enough => look,
                _ => break,
            };
            let candidates = self.search(&left, look);
            let mut spectrum = left.clone();
            self.plans.plan(self.len(), false).run(&mut spectrum);
            let slow = self.plans.plan(self.len() * SLOW / self.symbol(), true);
            let (shared, slow) = (&*self, &slow);
            let mut items = candidates;
            let tried = map_parallel(&mut items, |c| shared.read(&spectrum, slow, *c, look));
            // A signal is often read from several places near it. The clearest
            // is the closest.
            let mut reads = Vec::new();
            for tried in tried {
                match tried {
                    Tried::Read(read) => reads.push(read),
                    Tried::Unread(place) => unread.push(place),
                    Tried::Nothing => {}
                }
            }
            reads.sort_by(|a, b| b.quality.total_cmp(&a.quality));
            // One guess is enough at the chosen place, and one in the rest of
            // the band, which does not use up the first.
            let place = number >= looks;
            let mut guess = found
                .iter()
                .any(|(read, _, n)| read.assumed && (*n >= looks) == place);
            // Away from it, what is left of a signal that was read can pass for
            // another one to the same station.
            let beside = |read: &Read| {
                let near = 1.5 * self.mode.width_hz();
                found
                    .iter()
                    .any(|(old, ..)| (old.base_hz - read.base_hz).abs() < near)
            };
            reads.retain(|read| {
                !read.assumed || (place || !beside(read)) && !std::mem::replace(&mut guess, true)
            });
            let before = found.len();
            for read in reads {
                let known = |(old, ..): &(Read, f32, usize)| old.message == read.message;
                if found.iter().any(known) {
                    continue;
                }
                let (read, power) = self.subtract(&mut left, read);
                let remains = |&(base_hz, strong): &(f64, f32)| {
                    (base_hz - read.base_hz).abs() < 1.5 * self.mode.width_hz()
                        && power < strong * LEAST_BESIDE
                };
                if powers.iter().any(remains) {
                    continue;
                }
                powers.push((read.base_hz, power));
                let floor = noise.around(read.base_hz + self.mode.width_hz() / 2.0);
                // The path is followed in 0.3 of a tone's width, noise included.
                let own = power - 0.3 * floor / self.mode.symbol_s() as f32;
                let snr = 10.0 * (own / (floor * 2_500.0)).max(1.0e-3).log10();
                found.push((read, snr, number));
            }
            enough = found.len() == before && number > 0;
        }
        self.remember(unread);
        if let Some(joiner) = &mut self.joiner {
            joiner.next(self.period);
        }
        // Calls first, so that the order does not matter for the codes.
        let empty = CallBook::default();
        for (read, ..) in &found {
            let text = if self.mode.is_js8() {
                None
            } else {
                unpack(read.message, &empty)
            };
            if let Some(text) = text {
                calls_in(&text).for_each(|call| calls.hear(call));
            }
        }
        let mut out: Vec<Decode> = found
            .into_iter()
            .filter_map(|(read, snr_db, number)| {
                let text = match &mut self.joiner {
                    Some(joiner) => joiner.add(read.message, read.base_hz),
                    None => unpack(read.message, calls)?,
                };
                Some(Decode {
                    text,
                    bits: read.message,
                    snr_db,
                    dt_s: (read.start_s - self.mode.start_s()) as f32,
                    freq_hz: read.base_hz as f32,
                    drift_hz: None,
                    quality: read.quality,
                    subtracted: (1..looks).contains(&number),
                    guessed: read.guessed,
                    focused: number >= looks,
                    assumed: read.assumed,
                    combined: read.combined,
                })
            })
            .collect();
        out.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
        out
    }

    fn focus(&self, hz: f64) -> Look {
        Look {
            from_hz: (hz - FOCUS_HZ).max(0.0),
            to_hz: hz + FOCUS_HZ,
            candidates: 200,
            lags: 8,
            least_score: 1.5,
            least_known: 0.7 * least_known(self.mode),
            flips: Depth::Deep.flips(self.mode),
            extra: Extra::Place,
        }
    }

    /// The audio as complex samples at [`RATE`], and its noise.
    fn prepare(&mut self, audio: &[f32], rate: SampleRate) -> (Vec<Complex32>, Noise) {
        let len = self.len();
        let from = (len as f64 * f64::from(rate.hz()) / RATE).round() as usize;
        let mut samples = vec![Complex32::default(); from];
        for (slot, &sample) in samples.iter_mut().zip(audio) {
            slot.re = if sample.is_finite() { sample } else { 0.0 };
        }
        self.plans.plan(from, false).run(&mut samples);
        // Only positive frequencies, so each signal is there once.
        let mut out = vec![Complex32::default(); len];
        let kept = (from / 2).min(len);
        for (slot, value) in out[..kept].iter_mut().zip(&samples) {
            *slot = value * (2.0 / from as f32);
        }
        self.plans.plan(len, true).run(&mut out);
        let noise = Noise::new(&out, &self.plans.plan(NOISE_LEN, false));
        (out, noise)
    }

    /// Where the known tones stand out, the clearest first.
    fn search(&mut self, audio: &[Complex32], look: Look) -> Vec<Candidate> {
        let symbol = self.symbol();
        // Four steps to a tone in time and two in frequency.
        let (step, size) = (symbol / 4, symbol * 2);
        let bin_hz = RATE / size as f64;
        let tones = self.mode.tones();
        let first = (look.from_hz / bin_hz) as usize;
        let last = ((look.to_hz / bin_hz) as usize).min(size - 2 * tones);
        let bins = last - first + 2 * tones;
        let columns = audio.len() / step;
        let plan = self.plans.plan(size, false);
        // Every bin, one row for each step in time.
        let mut starts: Vec<usize> = (0..columns).map(|n| n * step).collect();
        let rows: Vec<Vec<Complex32>> = map_parallel(&mut starts, |start| {
            let mut buffer = vec![Complex32::default(); size];
            let end = (*start + symbol).min(audio.len());
            buffer[..end - *start].copy_from_slice(&audio[*start..end]);
            plan.run(&mut buffer);
            buffer[first..first + bins].to_vec()
        });
        // Tones that belong together, up to four in a row.
        let runs: Vec<(usize, &[u8])> = self
            .mode
            .sync()
            .iter()
            .flat_map(|&(at, known)| {
                let split = known.chunks(4).enumerate();
                split.map(move |(n, part)| (at + 4 * n, part))
            })
            .collect();
        // Their phases add up only at the right frequency, so a bin is divided.
        let turns: Vec<[Complex32; 4]> = (0..2 * FINE)
            .map(|n| {
                let tone = (n % FINE) as f64 / FINE as f64 / 2.0 - 0.25 + 0.25 / FINE as f64;
                let bin = if n < FINE { 0.0 } else { 0.5 };
                std::array::from_fn(|k| {
                    Complex32::from_polar(1.0, (-TAU * (tone + bin) * k as f64) as f32)
                })
            })
            .collect();
        let nominal = (self.mode.start_s() / self.mode.symbol_s() * 4.0).round() as i64;
        let (early, late) = match self.mode {
            FtMode::Ft8 | FtMode::Js8Normal | FtMode::Js8Fast => (62, 60),
            FtMode::Ft4 | FtMode::Js8Turbo => (90, 84),
            FtMode::Js8Slow => (31, 30),
        };
        let groups = self.mode.sync().len();
        let of_group = runs.len() / groups;
        let mut places: Vec<usize> = (0..=last - first).collect();
        let scored = map_parallel(&mut places, |&mut bin| {
            let turns = &turns[(first + bin) % 2 * FINE..][..FINE];
            let score = |lag: i64| {
                let mut on = [[0.0f32; FINE]; 8];
                let mut off = [0.0f32; 8];
                for (n, &(start, known)) in runs.iter().enumerate() {
                    let mut sums = [Complex32::default(); FINE];
                    for (k, &tone) in known.iter().enumerate() {
                        let at = lag + 4 * (start + k) as i64;
                        let Some(row) = usize::try_from(at).ok().and_then(|at| rows.get(at)) else {
                            continue;
                        };
                        let here = row[bin + 2 * usize::from(tone)];
                        for (sum, turn) in sums.iter_mut().zip(turns) {
                            *sum += here * turn[k];
                        }
                        let all: f32 = (0..tones).map(|t| row[bin + 2 * t].norm_sqr()).sum();
                        off[n] += (all - here.norm_sqr()) / (tones - 1) as f32;
                    }
                    on[n] = sums.map(|sum| sum.norm_sqr());
                }
                // All groups of known tones, and all but the first or the last,
                // for a signal that was cut or disturbed there.
                let ratio = |from: usize, to: usize| {
                    let part = from * of_group..to * of_group;
                    let quiet: f32 = off[part.clone()].iter().sum();
                    let loud = |fine: usize| on[part.clone()].iter().map(|r| r[fine]).sum::<f32>();
                    let best = (0..FINE).map(|fine| (fine, loud(fine) / quiet.max(1.0e-20)));
                    best.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0))
                };
                let whole = ratio(0, groups);
                let cut = [ratio(1, groups), ratio(0, groups - 1)];
                cut.into_iter()
                    .map(|(fine, score)| (fine, 0.8 * score))
                    .fold(whole, |a, b| if b.1 > a.1 { b } else { a })
            };
            let mut scores: Vec<(i64, usize, f32)> = (nominal - early..=nominal + late)
                .map(|lag| {
                    let (fine, score) = score(lag);
                    (lag, fine, score)
                })
                .collect();
            let mut kept = Vec::new();
            while kept.len() < look.lags {
                let Some(top) = scores.iter().copied().max_by(|a, b| a.2.total_cmp(&b.2)) else {
                    break;
                };
                let (lag, fine, score) = top;
                kept.push((bin * FINE + fine, lag, score));
                scores.retain(|(other, ..)| (other - lag).abs() > 4);
            }
            kept
        });
        let mut all: Vec<(usize, i64, f32)> = scored.into_iter().flatten().collect();
        all.retain(|c| c.2 > look.least_score);
        all.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut kept: Vec<(usize, i64, f32)> = Vec::new();
        for c in all {
            let same = |k: &(usize, i64, f32)| k.0.abs_diff(c.0) < FINE && (k.1 - c.1).abs() <= 2;
            if !kept.iter().any(same) {
                kept.push(c);
                if kept.len() == look.candidates {
                    break;
                }
            }
        }
        kept.into_iter()
            .map(|(place, lag, _)| Candidate {
                base_hz: (first as f64 + (place as f64 + 0.5) / FINE as f64 - 0.5) * bin_hz,
                start_s: lag as f64 * step as f64 / RATE,
            })
            .collect()
    }

    /// Line a candidate up and try to read it.
    fn read(&self, spectrum: &[Complex32], slow: &Transform, c: Candidate, look: Look) -> Tried {
        let mode = self.mode;
        let piece = Piece::new(mode, spectrum, slow, c.base_hz);
        let (start, shift_hz) = piece.line_up(mode, (c.start_s * piece.rate).round() as i64);
        let heard = piece.tones(mode, start, shift_hz);
        let known = mode
            .sync()
            .iter()
            .flat_map(|&(at, known)| heard[at..].iter().zip(known));
        let known = standing_out(mode, known);
        if known < look.least_known {
            return Tried::Nothing;
        }
        let soft = soft_bits(mode, &heard);
        let read = |message: u128, least: f32, guessed: bool| {
            let quality = standing_out(mode, heard.iter().zip(&tones(mode, message)));
            let sound = quality >= least && is_message(mode, message);
            sound.then_some(Read {
                message,
                base_hz: piece.base_hz + shift_hz,
                start_s: start as f64 / piece.rate,
                quality,
                guessed,
                assumed: false,
                combined: false,
            })
        };
        let mut beliefs = Vec::with_capacity(soft.len());
        for soft in &soft {
            let (found, belief) = self.code.propagate(soft);
            if let Some(found) = found {
                return match read(mode.whiten(found.message), LEAST_CORRECTED, false) {
                    Some(read) => Tried::Read(read),
                    None => Tried::Nothing,
                };
            }
            beliefs.push(belief);
        }
        let Some(flips) = look.flips else {
            return Tried::Nothing;
        };
        for soft in soft.iter().chain(&beliefs) {
            if let Some(found) = self.code.closest(soft, flips) {
                if let Some(read) = read(mode.whiten(found.message), least_guessed(mode), true) {
                    return Tried::Read(read);
                }
            }
        }
        if look.extra == Extra::None {
            return Tried::Nothing;
        }
        let here = Unread {
            base_hz: piece.base_hz + shift_hz,
            start_s: start as f64 / piece.rate,
            known,
            soft,
        };
        let mut best: Option<(f32, Read)> = None;
        // Away from the chosen place anyone can call, but the station that is
        // being answered is expected there only.
        let all = look.extra == Extra::Place;
        for known in self.known.iter().filter(|k| all || !k.names_both()) {
            for soft in &here.soft {
                let Some(bits) = self.with_known(known, soft) else {
                    continue;
                };
                let sent = tones(mode, bits);
                // The tones of what was assumed speak for any message from
                // that station, so only the others say whether it is this one.
                let own = known.open_symbols(mode);
                let own = own.iter().map(|&at| (&heard[at], &sent[at]));
                let clear = standing_out(mode, own);
                let least = least_assumed(mode, known) * if all { 1.0 } else { elsewhere(mode) };
                if clear < least || best.is_some_and(|(b, _)| b >= clear) {
                    continue;
                }
                best = read(bits, 0.0, true).map(|read| (clear, read)).or(best);
            }
        }
        if let Some((_, read)) = best {
            return Tried::Read(Read {
                assumed: true,
                ..read
            });
        }
        for old in self.same_turn().filter(|old| here.is_near(old)) {
            for (now, old) in here.soft.iter().zip(&old.soft) {
                let both = std::array::from_fn(|bit| now[bit] + old[bit]);
                let found = self.code.propagate(&both).0;
                let found = found.or_else(|| self.code.closest(&both, 1));
                let read = found.and_then(|found| {
                    read(
                        mode.whiten(found.message),
                        least_combined(mode),
                        found.guessed,
                    )
                });
                if let Some(read) = read {
                    return Tried::Read(Read {
                        combined: true,
                        ..read
                    });
                }
            }
        }
        Tried::Unread(here)
    }

    /// The message if `known` is right, before anything speaks for it.
    fn with_known(&self, known: &Known, soft: &[f32; CODE_BITS]) -> Option<u128> {
        let mode = self.mode;
        if known.is_whole() {
            return Some(known.bits);
        }
        let sure = 2.0 * soft.iter().fold(0.0f32, |top, s| top.max(s.abs()));
        let sent = mode.whiten(known.bits);
        let mut soft = *soft;
        for (at, slot) in soft.iter_mut().take(MESSAGE_BITS as usize).enumerate() {
            let place = MESSAGE_BITS as usize - 1 - at;
            if known.mask >> place & 1 == 1 {
                *slot = if sent >> place & 1 == 1 { sure } else { -sure };
            }
        }
        let found = self.code.propagate(&soft).0;
        let found = found.or_else(|| self.code.closest(&soft, 2))?;
        let bits = mode.whiten(found.message);
        ((bits ^ known.bits) & known.mask == 0).then_some(bits)
    }

    /// What was not read in the last periods in which the same station sent.
    fn same_turn(&self) -> impl Iterator<Item = &Unread> {
        let now = self.period.unwrap_or(i64::MIN);
        let same = move |e: &&Earlier| matches!(now.checked_sub(e.period), Some(2 | 4));
        self.earlier.iter().filter(same).flat_map(|e| &e.unread)
    }

    fn remember(&mut self, mut unread: Vec<Unread>) {
        let Some(period) = self.period else {
            self.earlier.clear();
            return;
        };
        self.earlier
            .retain(|e| (1..4).contains(&(period - e.period)));
        unread.sort_by(|a, b| b.known.total_cmp(&a.known));
        // Every look finds the same places again. Only the clearest counts.
        let mut kept: Vec<Unread> = Vec::new();
        for place in unread {
            if kept.len() == KEPT_UNREAD {
                break;
            }
            if !kept.iter().any(|k| k.is_same(&place)) {
                kept.push(place);
            }
        }
        let unread = kept;
        self.earlier.push(Earlier { period, unread });
    }

    /// Take a signal that was read out of the audio. Gives its place more
    /// closely, and its power.
    fn subtract(&self, audio: &mut [Complex32], read: Read) -> (Read, f32) {
        let mode = self.mode;
        let sent = tones(mode, read.message);
        let mut wave: Vec<Complex32> = shape(mode, &sent, RATE)
            .enumerate()
            .map(|(n, (phase, height))| {
                let turn = TAU * (read.base_hz * n as f64 / RATE).fract() + phase;
                Complex32::from_polar(height as f32, turn as f32)
            })
            .collect();
        let at = |start: i64, n: usize| {
            usize::try_from(start + n as i64)
                .ok()
                .and_then(|at| audio.get(at).copied())
                .unwrap_or_default()
        };
        // Products are summed over a few milliseconds before anything else.
        let part = self.symbol() / 16;
        let follow = |wave: &[Complex32], start: i64| -> Vec<Complex32> {
            wave.chunks(part)
                .enumerate()
                .map(|(k, wave)| {
                    wave.iter()
                        .enumerate()
                        .map(|(n, w)| at(start, k * part + n) * w.conj())
                        .sum()
                })
                .collect()
        };
        // Two tones at a time stay together on any path worth reading.
        let strength = |start: i64| -> f32 {
            follow(&wave, start)
                .chunks(32)
                .map(|c| c.iter().sum::<Complex32>().norm_sqr())
                .sum()
        };
        let near = (read.start_s * RATE).round() as i64;
        let coarse = self.symbol() as i64 / SLOW as i64;
        let mut start = near;
        for step in [4, 2, 1, 1]
            .map(|n| n * coarse)
            .into_iter()
            .chain([2, 4, 8, 16].map(|n| coarse / n))
        {
            let step = step.max(1);
            start = [start, start - step, start + step]
                .into_iter()
                .max_by(|&a, &b| strength(a).total_cmp(&strength(b)))
                .unwrap_or(start);
        }
        // What is left of the frequency turns the products from one tone to the next.
        let turning = follow(&wave, start);
        let lag = 16;
        let turn: Complex32 = turning
            .iter()
            .zip(&turning[lag..])
            .map(|(a, b)| b * a.conj())
            .sum();
        let off_hz = f64::from(turn.arg()) / TAU / mode.symbol_s();
        for (n, w) in wave.iter_mut().enumerate() {
            *w *= Complex32::from_polar(1.0, (TAU * off_hz * n as f64 / RATE) as f32);
        }
        let gain = follow(&wave, start);
        let power: Vec<f32> = wave
            .chunks(part)
            .map(|w| w.iter().map(Complex32::norm_sqr).sum())
            .collect();
        // How the path changes, over about two tones to each side.
        let reach = 32i64;
        let weight = |d: i64| (TAU as f32 * d as f32 / (4 * reach) as f32).cos();
        let smooth: Vec<Complex32> = (0..gain.len() as i64)
            .map(|k| {
                let (mut sum, mut all) = (Complex32::default(), 1.0e-9);
                for d in -reach..=reach {
                    if let Some(at) = usize::try_from(k + d).ok().filter(|&at| at < gain.len()) {
                        sum += gain[at] * weight(d);
                        all += power[at] * weight(d);
                    }
                }
                sum / all
            })
            .collect();
        let gain_at = |n: usize| {
            let x = (n as f32 + 0.5) / part as f32 - 0.5;
            let low = (x.max(0.0) as usize).min(smooth.len() - 1);
            let high = (low + 1).min(smooth.len() - 1);
            let share = (x - low as f32).clamp(0.0, 1.0);
            smooth[low] * (1.0 - share) + smooth[high] * share
        };
        for (n, wave) in wave.iter().enumerate() {
            if let Some(slot) = usize::try_from(start + n as i64)
                .ok()
                .and_then(|at| audio.get_mut(at))
            {
                *slot -= gain_at(n) * wave;
            }
        }
        let mean = smooth.iter().map(Complex32::norm_sqr).sum::<f32>() / smooth.len() as f32;
        let read = Read {
            start_s: start as f64 / RATE,
            base_hz: read.base_hz + off_hz,
            ..read
        };
        (read, mean)
    }
}

/// Whether these bits can be a message. Every frame of JS8 says something,
/// but only its faster and slower speeds have frames of nothing but text.
fn is_message(mode: FtMode, bits: u128) -> bool {
    if mode.is_js8() {
        return js8::is_frame(mode, bits);
    }
    unpack(bits, &CallBook::default()).is_some()
}

/// What became of a candidate.
enum Tried {
    Read(Read),
    Unread(Unread),
    Nothing,
}

impl Unread {
    /// The same signal may be at both places: a transmitter and a clock hold
    /// that well from one minute to the next.
    fn is_near(&self, other: &Self) -> bool {
        (self.base_hz - other.base_hz).abs() < 2.0 && (self.start_s - other.start_s).abs() < 0.06
    }

    /// Two looks lined up on the same signal of one period.
    fn is_same(&self, other: &Self) -> bool {
        (self.base_hz - other.base_hz).abs() < 0.5 && (self.start_s - other.start_s).abs() < 0.01
    }
}

/// Candidates kept of a period, the clearest first.
const KEPT_UNREAD: usize = 120;

/// Least of [`standing_out`] for the part of a message that was not assumed.
/// The more is known, the fewer messages noise has to choose from. A closing
/// word has no check sum of its own left, so two calls that differ from the
/// expected ones by one letter can still pass for them.
fn least_assumed(mode: FtMode, known: &Known) -> f32 {
    let of_ft8 = match known.mask.count_ones() {
        MESSAGE_BITS => 0.12,
        56.. => 0.14,
        _ => 0.15,
    };
    of_ft8 * chance(mode)
}

/// How much more a guess away from the chosen place has to stand out. Noise has
/// the whole band to look like a message to the operator in.
fn elsewhere(mode: FtMode) -> f32 {
    match mode {
        FtMode::Ft4 => 1.3,
        _ => 1.15,
    }
}

/// Least for all of a message that was read from two periods.
fn least_combined(mode: FtMode) -> f32 {
    0.12 * chance(mode)
}

/// FT4 has half the tones, so noise looks half as much again like a message.
fn chance(mode: FtMode) -> f32 {
    match mode {
        FtMode::Ft4 => 1.5,
        _ => 1.0,
    }
}

/// Reach of the closer look to each side of the chosen place, in hertz.
pub const FOCUS_HZ: f64 = 25.0;
/// Parts a bin of the search is divided into.
const FINE: usize = 4;
/// Least a candidate has to stand out of what is around it.
const LEAST_SCORE: f32 = 2.5;
/// Taking a strong signal out leaves a trace of it. What is read in its place
/// at less than this share of its power, 45 dB down, is that trace.
const LEAST_BESIDE: f32 = 3.0e-5;
/// Least of [`standing_out`] for a message. One word in 16,000 passes the
/// check sum by chance, and scores about 0.1. Signals that can be read at all
/// score more than 0.2.
const LEAST_CORRECTED: f32 = 0.15;
/// The same for one found by ordered statistics, which finds one in noise too.
fn least_guessed(mode: FtMode) -> f32 {
    match mode {
        FtMode::Ft4 => 0.23,
        _ => 0.18,
    }
}

/// Least the known tones stand out in a candidate that is worth the work.
/// Nearly all of what noise offers is below it.
fn least_known(mode: FtMode) -> f32 {
    match mode {
        FtMode::Ft4 => 0.15,
        _ => 0.11,
    }
}

/// The audio around one candidate, brought down so that its lowest tone is at
/// 0 Hz, with [`SLOW`] samples to a tone.
struct Piece {
    samples: Vec<Complex32>,
    rate: f64,
    /// Frequency that is at 0 Hz now.
    base_hz: f64,
}

impl Piece {
    fn new(mode: FtMode, spectrum: &[Complex32], slow: &Transform, base_hz: f64) -> Self {
        let rate = SLOW as f64 / mode.symbol_s();
        let bin_hz = RATE / spectrum.len() as f64;
        let len = (rate / bin_hz).round() as usize;
        let base = (base_hz / bin_hz).round() as i64;
        let below = (len - (mode.tones() * len / SLOW)) as i64 / 2;
        let mut samples = vec![Complex32::default(); len];
        for n in -below..len as i64 - below {
            if let Some(value) = usize::try_from(base + n).ok().and_then(|n| spectrum.get(n)) {
                samples[n.rem_euclid(len as i64) as usize] = value / spectrum.len() as f32;
            }
        }
        slow.run(&mut samples);
        Self {
            samples,
            rate,
            base_hz: base as f64 * bin_hz,
        }
    }

    fn at(&self, n: i64) -> Complex32 {
        usize::try_from(n)
            .ok()
            .and_then(|n| self.samples.get(n).copied())
            .unwrap_or_default()
    }

    /// The start and the shift in frequency at which the known tones are
    /// strongest, near `start`.
    fn line_up(&self, mode: FtMode, start: i64) -> (i64, f64) {
        let wide = 0.5 / mode.symbol_s() / 2.0;
        let groups: Vec<(i64, Vec<Complex32>)> = mode
            .sync()
            .iter()
            .map(|&(at, known)| {
                let wave = shape(mode, known, self.rate)
                    .map(|(phase, _)| Complex32::from_polar(1.0, -phase as f32));
                ((at * SLOW) as i64, wave.collect())
            })
            .collect();
        let look = |starts: &mut dyn Iterator<Item = i64>, shifts: &[f64]| {
            let mut best = (0.0f32, start, 0.0f64);
            for start in starts {
                for &shift in shifts {
                    let turn = Complex32::from_polar(1.0, (-TAU * shift / self.rate) as f32);
                    let mut sum = 0.0;
                    for (at, wave) in &groups {
                        let mut phase = Complex32::new(1.0, 0.0);
                        let mut total = Complex32::default();
                        for (n, w) in wave.iter().enumerate() {
                            total += self.at(start + at + n as i64) * w * phase;
                            phase *= turn;
                        }
                        sum += total.norm_sqr();
                    }
                    if sum > best.0 {
                        best = (sum, start, shift);
                    }
                }
            }
            (best.1, best.2)
        };
        // Time and frequency can stand in for each other in the first search,
        // so it may have been off in both. Look around widely, then closely.
        let shifts = |around: f64, reach: i32, step: f64| -> Vec<f64> {
            (-reach..=reach)
                .map(|n| around + f64::from(n) * step)
                .collect()
        };
        let (start, shift) = look(
            &mut (start - 10..=start + 10).step_by(2),
            &shifts(0.0, 6, wide / 4.0),
        );
        look(&mut (start - 1..=start + 1), &shifts(shift, 2, wide / 10.0))
    }

    /// The strength and phase of every tone in every symbol.
    fn tones(&self, mode: FtMode, start: i64, shift_hz: f64) -> Vec<[Complex32; 8]> {
        let turns: Vec<Vec<Complex32>> = (0..mode.tones())
            .map(|tone| {
                let hz = tone as f64 / mode.symbol_s() + shift_hz;
                (0..SLOW)
                    .map(|n| Complex32::from_polar(1.0, (-TAU * hz * n as f64 / self.rate) as f32))
                    .collect()
            })
            .collect();
        (0..mode.symbols())
            .map(|symbol| {
                let from = start + (symbol * SLOW) as i64;
                // The shift goes on turning from one symbol to the next.
                let turned = TAU * shift_hz * (symbol * SLOW) as f64 / self.rate;
                let back = Complex32::from_polar(1.0, -(turned % TAU) as f32);
                let mut out = [Complex32::default(); 8];
                for (slot, turn) in out.iter_mut().zip(&turns) {
                    let sum: Complex32 = turn
                        .iter()
                        .enumerate()
                        .map(|(n, turn)| self.at(from + n as i64) * turn)
                        .sum();
                    *slot = sum * back;
                }
                out
            })
            .collect()
    }
}

/// Soft bits from groups of one, two and more tones. Each set stands alone.
fn soft_bits(mode: FtMode, heard: &[[Complex32; 8]]) -> Vec<[f32; CODE_BITS]> {
    let sizes: &[usize] = match mode {
        FtMode::Ft4 => &[1, 2, 4],
        _ => &[1, 2, 3],
    };
    let bits = mode.bits();
    let mut sets: Vec<[f32; CODE_BITS]> = Vec::new();
    for &size in sizes {
        let mut soft = [0.0f32; CODE_BITS];
        for (group, &start) in mode.data().iter().enumerate() {
            let mut at = 0;
            while at < GROUP {
                let size = size.min(GROUP - at);
                let symbols = &heard[start + at..start + at + size];
                let count = size * bits;
                let (mut one, mut zero) = ([0.0f32; 9], [0.0f32; 9]);
                each_sum(
                    symbols,
                    mode.gray(),
                    Complex32::default(),
                    0,
                    &mut |sum, value| {
                        let strength = sum.norm_sqr();
                        for bit in 0..count {
                            let side = if value >> (count - 1 - bit) & 1 == 1 {
                                &mut one[bit]
                            } else {
                                &mut zero[bit]
                            };
                            *side = side.max(strength);
                        }
                    },
                );
                let from = (group * GROUP + at) * bits;
                for bit in 0..count {
                    soft[from + bit] = one[bit].sqrt() - zero[bit].sqrt();
                }
                at += size;
            }
        }
        even_out(&mut soft);
        sets.push(soft);
    }
    // Where the sets agree the bit is surer.
    let mut together = [0.0f32; CODE_BITS];
    for (bit, slot) in together.iter_mut().enumerate() {
        *slot = sets.iter().map(|set| set[bit]).sum();
    }
    even_out(&mut together);
    sets.push(together);
    sets
}

/// Call `f` with the sum over every sequence of tones and the bits it carries.
fn each_sum(
    symbols: &[[Complex32; 8]],
    gray: &[u8],
    sum: Complex32,
    value: u32,
    f: &mut impl FnMut(Complex32, u32),
) {
    let Some((first, rest)) = symbols.split_first() else {
        return f(sum, value);
    };
    let bits = gray.len().trailing_zeros();
    for (tone, &code) in first.iter().zip(gray) {
        each_sum(rest, gray, sum + tone, value << bits | u32::from(code), f);
    }
}

/// Scale soft bits so that sets of different strength look alike.
fn even_out(soft: &mut [f32; CODE_BITS]) {
    let power = soft.iter().map(|s| s * s).sum::<f32>() / CODE_BITS as f32;
    let scale = 2.8 / power.sqrt().max(1.0e-20);
    soft.iter_mut().for_each(|s| *s *= scale);
}

/// How much of the power in all tones is in the ones that were sent, with 0
/// for what noise would give and 1 for a signal without noise.
fn standing_out<'a>(
    mode: FtMode,
    pairs: impl Iterator<Item = (&'a [Complex32; 8], &'a u8)>,
) -> f32 {
    let (mut share, mut used) = (0.0, 0.0);
    for (heard, &sent) in pairs {
        let all: f32 = heard[..mode.tones()].iter().map(Complex32::norm_sqr).sum();
        if all > 0.0 {
            share += heard[usize::from(sent)].norm_sqr() / all;
            used += 1.0;
        }
    }
    let by_chance = 1.0 / mode.tones() as f32;
    (share / f32::max(used, 1.0) - by_chance) / (1.0 - by_chance)
}

const NOISE_LEN: usize = 2_048;
/// Bins of the noise taken together, about 300 Hz.
const NOISE_BINS: usize = 50;

/// Noise power in a hertz, along the band.
struct Noise(Vec<f32>);

impl Noise {
    fn new(audio: &[Complex32], plan: &Transform) -> Self {
        // The quietest stretch says what is there without the signals.
        let mut bins = vec![Vec::new(); NOISE_LEN];
        let mut buffer = vec![Complex32::default(); NOISE_LEN];
        for part in audio.chunks_exact(NOISE_LEN) {
            if part.iter().all(|s| s.norm_sqr() < 1.0e-14) {
                continue;
            }
            for (n, (slot, sample)) in buffer.iter_mut().zip(part).enumerate() {
                let hann = 0.5 - 0.5 * (TAU * n as f64 / NOISE_LEN as f64).cos();
                *slot = sample * hann as f32;
            }
            plan.run(&mut buffer);
            for (bin, value) in bins.iter_mut().zip(&buffer) {
                bin.push(value.norm_sqr());
            }
        }
        // The median of an exponential distribution is ln 2 of its mean.
        // The window keeps 3/8 of the power.
        // Taking the lower bins in `around` makes it 8 % too small.
        let scale = 1.08 / std::f32::consts::LN_2 / (0.375 * NOISE_LEN as f32) / RATE as f32;
        let typical = |values: &mut Vec<f32>| {
            if values.is_empty() {
                return 0.0;
            }
            let middle = values.len() / 2;
            *values.select_nth_unstable_by(middle, f32::total_cmp).1 * scale
        };
        Self(bins.iter_mut().map(typical).collect())
    }

    /// The noise near `hz`, not counting the busier half of the bins there.
    fn around(&self, hz: f64) -> f32 {
        let at = (hz / RATE * NOISE_LEN as f64) as usize;
        let from = at
            .saturating_sub(NOISE_BINS / 2)
            .min(NOISE_LEN - NOISE_BINS);
        let mut near = self.0[from..from + NOISE_BINS].to_vec();
        let part = NOISE_BINS * 3 / 10;
        near.select_nth_unstable_by(part, f32::total_cmp)
            .1
            .max(1.0e-20)
    }
}
