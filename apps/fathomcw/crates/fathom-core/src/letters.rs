//! Letter reader for a carrier at the noise floor.
//!
//! The other readers slice an envelope into marks and spaces and only then
//! group them into letters. Near the noise that first step throws away most
//! of the evidence: each element is decided on its own, from a magnitude
//! that has already lost the carrier's phase.
//!
//! This reader keeps the complex baseband. A mark is scored by the size of
//! the phasor summed over the whole mark, so a dah is integrated over its
//! full length (three dits) instead of three noisy pieces. And it reads
//! whole letters at once: a semi-Markov search over the Morse tree, where
//! every path spells valid letters and every element and gap has a length
//! near one, three or seven dits. Noise that would slice into a stray
//! element no longer fits any letter.
//!
//! Integrating a dah coherently needs the tone within about a hertz, so the
//! reader refines the frequency the detector gave it (within 2 Hz), and it
//! finds its own speed. The keyed level follows a fade, read from the
//! loudest keying within about 0.4 s of each moment. When letting single marks
//! lie below that level explains the signal clearly better, it fades faster
//! than that, and is read so.
//!
//! A call sent several times is then read once more with the evidence of
//! all its sendings summed (see [`combine_repeats`]).

use crate::callsign::is_plausible_callsign;
use crate::decode::{levenshtein, DecodedStream, SpeedRange, TimedChar};
use crate::morse::{encode_morse, UNKNOWN};

/// Quarter-dit bins: fine enough for a paddle's uneven gaps.
const BINS_PER_DIT: usize = 4;
/// Speed scan, words per minute.
const SLOWEST_WPM: f32 = 14.0;
const FASTEST_WPM: f32 = 42.0;
const WPM_STEP: f32 = 1.08;
/// Tone refinement: offsets from the detector's frequency, in hertz.
const TONE_STEP_HZ: f32 = 0.5;
const TONE_STEPS: i32 = 4;
/// How hard a length off its nominal is charged, per squared fraction.
const LENGTH_COST: f64 = 3.0;
/// Each letter costs this much, so noise is read as silence, not as E's.
const LETTER_COST: f64 = 1.0;
/// Silence costs a little per bin, so a stray letter is not needed to break
/// it up. It may only follow a word gap, so a letter gap cannot stretch into
/// silence to dodge its length cost.
const SILENCE_COST: f64 = 0.005;
/// The keyed level is taken from the loudest stretches, which noise pushes
/// up; this pulls it back toward the true level.
const LEVEL_SHRINK: f64 = 0.75;

/// Complex baseband in 1 ms sums. Bins of any length are built from these.
struct Baseband {
    /// Mixed samples summed over each millisecond.
    ms: Vec<(f64, f64)>,
}

impl Baseband {
    fn real(samples: &[f32], sample_rate: u32, freq_hz: f32) -> Self {
        Self::mix(samples.len(), sample_rate, freq_hz, |k| {
            (2.0 * f64::from(samples[k]), 0.0)
        })
    }

    fn iq(i: &[f32], q: &[f32], sample_rate: u32, freq_hz: f32) -> Self {
        let n = i.len().min(q.len());
        Self::mix(n, sample_rate, freq_hz, |k| {
            (f64::from(i[k]), f64::from(q[k]))
        })
    }

    fn mix(n: usize, sample_rate: u32, freq_hz: f32, at: impl Fn(usize) -> (f64, f64)) -> Self {
        let per_ms = (sample_rate / 1_000).max(1) as usize;
        let step = std::f64::consts::TAU * f64::from(freq_hz) / f64::from(sample_rate.max(1));
        let (step_cos, step_sin) = (step.cos(), step.sin());
        let (mut c, mut s) = (1.0f64, 0.0f64);
        let mut ms = Vec::with_capacity(n / per_ms + 1);
        let (mut acc_i, mut acc_q, mut count) = (0.0f64, 0.0f64, 0usize);
        for k in 0..n {
            let (x, y) = at(k);
            // (x + jy) * exp(-j phase)
            acc_i += x * c + y * s;
            acc_q += y * c - x * s;
            count += 1;
            if count == per_ms {
                ms.push((acc_i, acc_q));
                acc_i = 0.0;
                acc_q = 0.0;
                count = 0;
            }
            let nc = c * step_cos - s * step_sin;
            s = s * step_cos + c * step_sin;
            c = nc;
            if k % 4096 == 4095 {
                let norm = (c * c + s * s).sqrt();
                c /= norm;
                s /= norm;
            }
        }
        Self { ms }
    }

    /// Bins of `bin_ms` milliseconds, retuned by `offset_hz`.
    fn bins(&self, bin_ms: f64, offset_hz: f32) -> Vec<(f64, f64)> {
        let step = -std::f64::consts::TAU * f64::from(offset_hz) / 1_000.0;
        let (step_cos, step_sin) = (step.cos(), step.sin());
        let count = (self.ms.len() as f64 / bin_ms) as usize;
        let mut out = Vec::with_capacity(count);
        let (mut c, mut s) = (1.0f64, 0.0f64);
        let mut k = 0usize;
        for b in 0..count {
            let hi = (((b + 1) as f64 * bin_ms).round() as usize).min(self.ms.len());
            let mut acc = (0.0, 0.0);
            while k < hi {
                let (x, y) = self.ms[k];
                acc.0 += x * c - y * s;
                acc.1 += x * s + y * c;
                let nc = c * step_cos - s * step_sin;
                s = s * step_cos + c * step_sin;
                c = nc;
                k += 1;
            }
            out.push(acc);
        }
        out
    }
}

/// Noise power per millisecond, and the keyed amplitude per millisecond as
/// it moves through the copy.
struct Levels {
    noise: f64,
    /// Over the whole copy.
    amp: f64,
    /// Near each moment, one value per [`LEVEL_MS`].
    track: Vec<f64>,
    /// It dips under half its size between loud parts, slowly enough to be
    /// followed.
    slow_fade: bool,
}

const LEVEL_MS: f64 = 15.0;

impl Levels {
    /// Keyed amplitude at `ms` into the copy.
    fn at(&self, ms: f64) -> f64 {
        let k = ((ms / LEVEL_MS) as usize).min(self.track.len() - 1);
        self.track[k]
    }
}

fn levels(bb: &Baseband) -> Option<Levels> {
    const KEY_BINS: usize = 4;
    let bins = bb.bins(LEVEL_MS, 0.0);
    if bins.len() < 4 * KEY_BINS {
        return None;
    }
    let mut power: Vec<f64> = bins.iter().map(|(a, b)| a * a + b * b).collect();
    power.sort_by(f64::total_cmp);
    // The noise power of a bin is exponential; its one-third point is
    // ln(1.5) of the mean. Key-up fills well over a third of any copy.
    let noise = power[power.len() / 3] / LEVEL_MS / 1.5f64.ln();
    let keyed: Vec<f64> = bins
        .windows(KEY_BINS)
        .map(|w| {
            let (a, b) = w.iter().fold((0.0, 0.0), |s, x| (s.0 + x.0, s.1 + x.1));
            (a * a + b * b).sqrt() / (KEY_BINS as f64 * LEVEL_MS)
        })
        .collect();
    let top = |values: &[f64]| {
        let mut v = values.to_vec();
        v.sort_by(f64::total_cmp);
        v[v.len() * 9 / 10] * LEVEL_SHRINK
    };
    let amp = top(&keyed);
    // A fade moves the keyed level. Each moment takes the loudest keying
    // near it, over a span short enough to sit inside a 0.4 Hz trough.
    let moving: Vec<f64> = (0..bins.len())
        .map(|i| {
            let lo = i.saturating_sub(FADE_REACH).min(keyed.len() - 1);
            let hi = (i + FADE_REACH).min(keyed.len()).max(lo + 1);
            top(&keyed[lo..hi]).clamp(amp * FADE_FLOOR, amp)
        })
        .collect();
    // Near the noise the local level wanders on its own. Only a copy that
    // really fades, dipping under half its level between its loud parts,
    // follows it. The silence before and after the keying is not a fade.
    let loud = |l: &f64| *l >= amp * 0.8;
    let first = moving.iter().position(loud).unwrap_or(0);
    let last = moving.iter().rposition(loud).unwrap_or(0);
    let fades = moving[first..=last.max(first)]
        .iter()
        .any(|l| *l < amp * FADE_DIP);
    let low: Vec<bool> = moving[first..=last.max(first)]
        .iter()
        .map(|l| *l < amp * FADE_DIP)
        .collect();
    let track = if fades { moving } else { vec![amp; bins.len()] };
    (noise > 0.0 && amp > 0.0).then_some(Levels {
        noise,
        amp,
        track,
        slow_fade: fades && slow_dips(&low),
    })
}

/// Whether the level stays low for [`SLOW_DIP_MS`] at a stretch.
fn slow_dips(low: &[bool]) -> bool {
    low.split(|l| !l)
        .any(|run| run.len() as f64 * LEVEL_MS >= SLOW_DIP_MS)
}

/// A fade slower than this is followed whole, and its trough is the letter
/// reader's to read. A shorter one is told by its weak marks.
const SLOW_DIP_MS: f64 = 500.0;

/// A copy whose local level dips under this fraction of its own fades.
const FADE_DIP: f64 = 0.5;
/// The keyed level is read from this many [`LEVEL_MS`] steps either side
/// (about 0.4 s).
const FADE_REACH: usize = 25;
/// A fade's trough is followed down to this fraction of the copy's level,
/// no further: below it, a stretch of key-up would be scored against noise.
/// The level never rises above the copy's own, so noise between calls is
/// not read against a louder level than before.
const FADE_FLOOR: f64 = 0.3;

/// The Morse tree: node 0 is the root, each node one more dit or dah.
struct Tree {
    kids: Vec<[usize; 2]>,
    letter: Vec<Option<char>>,
    dah: Vec<bool>,
    parent: Vec<usize>,
}

/// Letters, figures and the signs found in calls. Near the noise a longer
/// alphabet only offers more ways to misread a call.
const IN_CALLS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789/?";
/// Signs of plain text. Without them a clear full stop reads as "AK".
const IN_TEXT: &str = ".,=+";

impl Tree {
    fn new(signs: &str) -> Self {
        let mut t = Self {
            kids: vec![[0, 0]],
            letter: vec![None],
            dah: vec![false],
            parent: vec![0],
        };
        for ch in signs.chars() {
            let mut node = 0;
            for e in encode_morse(&ch.to_string()).chars() {
                let k = usize::from(e == '-');
                if t.kids[node][k] == 0 {
                    t.kids.push([0, 0]);
                    t.letter.push(None);
                    t.dah.push(k == 1);
                    t.parent.push(node);
                    let id = t.kids.len() - 1;
                    t.kids[node][k] = id;
                }
                node = t.kids[node][k];
            }
            t.letter[node] = Some(ch);
        }
        t
    }
}

fn ln_i0(x: f64) -> f64 {
    if x < 3.75 {
        let t = (x / 3.75).powi(2);
        (1.0 + t
            * (3.515_622_9
                + t * (3.089_942_4
                    + t * (1.206_749_2 + t * (0.265_973_2 + t * (0.036_076_8 + t * 0.004_581_3))))))
            .ln()
    } else {
        x - 0.5 * (std::f64::consts::TAU * x).ln()
    }
}

struct Read {
    score: f64,
    letters: Vec<Letter>,
    /// Every mark, first bin to last.
    marks: Vec<(usize, usize)>,
}

/// How far under the nearby level a mark may lie on a fading signal, and what
/// that costs. A fade faster than the level is followed leaves dits this weak
/// at the bottom of each trough.
const WEAK_MARKS: [(f64, f64); 2] = [(0.6, 0.5), (0.35, 1.0)];
/// A signal fades when allowing weak marks explains it better by this much
/// for each letter. Steady keying gains less than 0.05 at any level, by
/// machine or by hand; a fade gains 0.5 to 5.
const FADING_GAIN: f64 = 0.15;
/// Far above the noise the shape of each mark's edges alone gains more than
/// that, and the more so the stronger the signal: up to 12 for a letter that
/// scores 2,600, where one at 10 dB scores 200. The gain has to beat this
/// times the square of the letter's score.
const FADING_EDGE: f64 = 2.0e-6;
/// Noise read with weak marks allowed is a run of dits (`E IE SEES H5`).
/// Morse text is about two fifths dahs, so a copy with fewer than this share
/// is not a fading signal.
const DAH_SHARE: f64 = 0.2;

fn sends_dahs(letters: &[Letter]) -> bool {
    let text: String = letters.iter().map(|l| l.0).collect();
    let keyed = crate::morse::keying(&text);
    let count = |mark: char| keyed.matches(mark).count() as f64;
    count('-') > DAH_SHARE * (count('-') + count('.'))
}

/// Bins at one dit length, summed so any mark's phasor is one subtraction.
struct Keyed<'a> {
    pre: Vec<(f64, f64)>,
    bin_ms: f64,
    lv: &'a Levels,
    /// Marks may be weaker than the level near them.
    weak: bool,
    /// The carrier's phase, when the marks around tell it.
    phase: Option<PhaseTrack>,
}

/// What the marks of an earlier read tell of the carrier's phase: their
/// phasors summed up to each bin and from each bin on, the nearer the more.
struct PhaseTrack {
    before: Vec<(f64, f64)>,
    after: Vec<(f64, f64)>,
}

/// How long a mark tells the phase of others, in milliseconds.
const PHASE_MS: f64 = 1_000.0;
/// The phase is never taken to be surer than this (von Mises concentration).
const PHASE_SUREST: f64 = 12.0;

/// Mean evidence of a letter below which a steady signal is near the noise. At
/// 10 dB in 500 Hz it is about 200, and at 0 dB about 20.
const FAINT_LETTER: f64 = 60.0;

/// Least of [`PhaseTrack::agreement`] for a phase that holds. Marks of a steady carrier
/// have over 0.9 even at -6 dB, and what is read in noise under 0.2. One that
/// drifts by a hertz lies between, and is read better without.
const PHASE_AGREEMENT: f64 = 0.85;

impl PhaseTrack {
    fn new(keyed: &Keyed, marks: &[(usize, usize)]) -> Self {
        let n = keyed.len();
        let keep = (-keyed.bin_ms / PHASE_MS).exp();
        let mut ends = vec![(0.0, 0.0); n + 1];
        let mut starts = vec![(0.0, 0.0); n + 1];
        for &(a, b) in marks {
            let z = keyed.phasor(a, b);
            // In units of the evidence of a mark.
            let per = 2.0 * keyed.lv.at((a + b) as f64 * keyed.bin_ms / 2.0) / keyed.lv.noise;
            for slot in [&mut ends[b], &mut starts[a]] {
                slot.0 += z.0 * per;
                slot.1 += z.1 * per;
            }
        }
        for t in 1..=n {
            let last = ends[t - 1];
            ends[t].0 += last.0 * keep;
            ends[t].1 += last.1 * keep;
            let next = starts[n + 1 - t];
            starts[n - t].0 += next.0 * keep;
            starts[n - t].1 += next.1 * keep;
        }
        Self {
            before: ends,
            after: starts,
        }
    }

    /// How well the marks agree with those around them, from -1 to 1.
    fn agreement(&self, keyed: &Keyed, marks: &[(usize, usize)]) -> f64 {
        let (mut along, mut all) = (0.0, 1e-9);
        for &(a, b) in marks {
            let ((x, y), (p, q)) = (keyed.phasor(a, b), self.around(a, b));
            along += (x * p + y * q) / (p * p + q * q).sqrt().max(1e-9);
            all += (x * x + y * y).sqrt();
        }
        along / all
    }

    /// What the marks outside bins a..b tell.
    fn around(&self, a: usize, b: usize) -> (f64, f64) {
        let (x, y) = (
            self.before[a].0 + self.after[b].0,
            self.before[a].1 + self.after[b].1,
        );
        let size = (x * x + y * y).sqrt();
        let part = (PHASE_SUREST / size.max(1e-9)).min(1.0);
        (x * part, y * part)
    }
}

impl<'a> Keyed<'a> {
    fn new(bins: &[(f64, f64)], bin_ms: f64, lv: &'a Levels, weak: bool) -> Self {
        let mut pre = vec![(0.0f64, 0.0f64); bins.len() + 1];
        for (i, b) in bins.iter().enumerate() {
            pre[i + 1] = (pre[i].0 + b.0, pre[i].1 + b.1);
        }
        Self {
            pre,
            bin_ms,
            lv,
            weak,
            phase: None,
        }
    }

    fn phasor(&self, a: usize, b: usize) -> (f64, f64) {
        let (from, to) = (self.pre[a], self.pre[b]);
        (to.0 - from.0, to.1 - from.1)
    }

    fn len(&self) -> usize {
        self.pre.len() - 1
    }

    /// Log-likelihood that bins a..b are one keyed mark rather than noise:
    /// the summed phasor is Rician when keyed, Rayleigh when not.
    fn mark(&self, a: usize, b: usize) -> f64 {
        let (pre, bin_ms, lv) = (&self.pre, self.bin_ms, self.lv);
        let (x, y) = (pre[b].0 - pre[a].0, pre[b].1 - pre[a].1);
        let ms = (b - a) as f64 * bin_ms;
        let var = lv.noise * ms / 2.0;
        let nu = lv.at((a + b) as f64 * bin_ms / 2.0) * ms;
        let size = (x * x + y * y).sqrt();
        let known = self.phase.as_ref().map(|p| p.around(a, b));
        let keyed_at = |nu: f64| {
            let fit = match known {
                // The phase is about that of the marks around.
                Some((p, q)) => {
                    let (x, y) = (x * nu / var + p, y * nu / var + q);
                    ln_i0((x * x + y * y).sqrt()) - ln_i0((p * p + q * q).sqrt())
                }
                None => ln_i0(size * nu / var),
            };
            fit - nu * nu / (2.0 * var)
        };
        let full = keyed_at(nu);
        if !self.weak {
            return full;
        }
        WEAK_MARKS
            .iter()
            .map(|(part, cost)| keyed_at(nu * part) - cost)
            .fold(full, f64::max)
    }
}

/// One pass at a fixed dit length: the best spelling of `n` bins, where
/// `mark` scores bins a..b as one keyed mark.
fn read_bins(n: usize, mark: impl Fn(usize, usize) -> f64, tree: &Tree) -> Read {
    let d = BINS_PER_DIT as f64;
    let span = |lo: f64, hi: f64, nominal: f64| {
        (
            (lo * d).round().max(1.0) as usize,
            (hi * d).round() as usize,
            nominal * d,
        )
    };
    let dit = span(0.75, 1.25, 1.0);
    let dah = span(2.6, 3.4, 3.0);
    let element_gap = span(0.75, 1.25, 1.0);
    let letter_gap = span(2.2, 4.5, 3.0);
    let word_gap = ((4.5 * d).round() as usize + 1, (9.0 * d) as usize, 7.0 * d);
    let cost = |len: usize, nominal: f64, w: f64| {
        let x = (len as f64 - nominal) / nominal;
        w * x * x
    };
    let nodes = tree.kids.len();
    let none = f64::NEG_INFINITY;
    // root[t]: between letters at bin t. how: 0 silence, 1 letter gap, 2 word gap.
    let mut root = vec![none; n + 1];
    let mut root_from = vec![(0usize, 0usize, 0u8); n + 1];
    let mut marks = vec![none; nodes * (n + 1)];
    let mut mark_from = vec![0u32; nodes * (n + 1)];
    let mut gaps = vec![none; nodes * (n + 1)];
    let mut gap_from = vec![0u32; nodes * (n + 1)];
    // The best letter ending at each bin, so a gap looks back at one value
    // per bin instead of every letter.
    let mut ended = vec![(none, 0usize); n + 1];
    let at = |node: usize, t: usize| t * nodes + node;
    let max_mark = dah.1.max(dit.1);
    let mut scored = vec![none; max_mark + 1];
    root[0] = 0.0;
    for t in 1..=n {
        // Each mark length is scored once per bin, not once per letter.
        for (len, slot) in scored.iter_mut().enumerate() {
            let in_range = (dit.0..=dit.1).contains(&len) || (dah.0..=dah.1).contains(&len);
            *slot = if in_range && len <= t {
                mark(t - len, t)
            } else {
                none
            };
        }
        for node in 1..nodes {
            let (lo, hi, nominal) = if tree.dah[node] { dah } else { dit };
            let parent = tree.parent[node];
            let mut best = (none, 0u32);
            for (len, &score) in scored.iter().enumerate().take(hi.min(t) + 1).skip(lo) {
                let s = t - len;
                let from = if parent == 0 {
                    root[s]
                } else {
                    gaps[at(parent, s)]
                };
                if from == none {
                    continue;
                }
                let v = from + score - cost(len, nominal, LENGTH_COST);
                if v > best.0 {
                    best = (v, s as u32);
                }
            }
            marks[at(node, t)] = best.0;
            mark_from[at(node, t)] = best.1;
        }
        for node in 1..nodes {
            if tree.kids[node] == [0, 0] {
                continue;
            }
            let (lo, hi, nominal) = element_gap;
            let mut best = (none, 0u32);
            for len in lo..=hi.min(t) {
                let s = t - len;
                let from = marks[at(node, s)];
                if from == none {
                    continue;
                }
                let v = from - cost(len, nominal, LENGTH_COST);
                if v > best.0 {
                    best = (v, s as u32);
                }
            }
            gaps[at(node, t)] = best.0;
            gap_from[at(node, t)] = best.1;
        }
        // Silence only after a word gap or before the first letter.
        if root_from[t - 1].2 != 1 {
            let v = root[t - 1] - SILENCE_COST;
            if v > root[t] {
                root[t] = v;
                root_from[t] = (0, t - 1, 0);
            }
        }
        for (gap, how) in [(letter_gap, 1u8), (word_gap, 2u8)] {
            let (lo, hi, nominal) = gap;
            for len in lo..=hi.min(t) {
                let s = t - len;
                let (from, node) = ended[s];
                if from == none {
                    continue;
                }
                let v = from - cost(len, nominal, LENGTH_COST * 0.5) - LETTER_COST;
                if v > root[t] {
                    root[t] = v;
                    root_from[t] = (node, s, how);
                }
            }
        }
        for node in 1..nodes {
            if tree.letter[node].is_some() && marks[at(node, t)] > ended[t].0 {
                ended[t] = (marks[at(node, t)], node);
            }
        }
    }
    let mut letters = Vec::new();
    let mut spans = Vec::new();
    let mut t = n;
    let mut broken = true;
    while t > 0 {
        let (node, s, how) = root_from[t];
        if how == 0 {
            broken = true;
            t = s;
            continue;
        }
        let letter = tree.letter[node].unwrap_or(UNKNOWN);
        let word = how == 2 || broken;
        let top = marks[at(node, s)];
        broken = false;
        let (mut node, mut end) = (node, s);
        loop {
            let start = mark_from[at(node, end)] as usize;
            spans.push((start, end));
            let parent = tree.parent[node];
            if parent == 0 {
                t = start;
                letters.push((letter, s, word, top - root[start], start));
                break;
            }
            end = gap_from[at(parent, start)] as usize;
            node = parent;
        }
    }
    letters.reverse();
    spans.reverse();
    Read {
        score: root[n],
        letters,
        marks: spans,
    }
}

/// A word at either end whose every letter is this weak is noise read as
/// E's and T's around the keying. A single dit inside "DE" scores about 3; a
/// real letter at the edge, like the closing K, scores far more.
const EDGE_EVIDENCE: f64 = 6.0;
/// Mean evidence per letter maps to a confidence: noise reads average
/// under 10, a clean copy over 20.
const CONFIDENT_FROM: f64 = 5.0;
const CONFIDENT_SPAN: f64 = 20.0;

/// Letter, end bin, whether a word gap (or silence) follows, the evidence
/// for the letter over silence, and its start bin.
type Letter = (char, usize, bool, f64, usize);

/// A call sent twice whose word gap the reader put one letter off:
/// "K9DXT EK9DXTE" for "K9DXTE K9DXTE". Near the noise a lone dit (E) or dah
/// (T) is the weakest letter, so a missed E at the end of one sending and a
/// noise dit at the start of the next shift the gap by one letter. Noise
/// does not spell the same call twice, so when moving one E or T across
/// the gap makes the two words the same plausible call, move it.
fn mend_slipped_repeat(letters: &mut [Letter]) {
    for _ in 0..8 {
        if !mend_one_slip(letters) {
            break;
        }
    }
}

fn mend_one_slip(letters: &mut [Letter]) -> bool {
    let mut starts = vec![0usize];
    for (k, l) in letters.iter().enumerate() {
        if l.2 && k + 1 < letters.len() {
            starts.push(k + 1);
        }
    }
    starts.push(letters.len());
    let word = |a: usize, b: usize, letters: &[Letter]| -> String {
        letters[a..b].iter().map(|l| l.0).collect()
    };
    for w in 0..starts.len().saturating_sub(2) {
        let (a, b, c) = (starts[w], starts[w + 1], starts[w + 2]);
        let first = word(a, b, letters);
        let second = word(b, c, letters);
        if first.len() < 2 || second.len() < 2 {
            continue;
        }
        let one_element = |ch: char| ch == 'E' || ch == 'T';
        // The second word's first letter belongs at the end of the first.
        let head = second.chars().next().unwrap_or(' ');
        if one_element(head) {
            let moved = format!("{first}{head}");
            if moved == second[1..] && is_plausible_callsign(&moved) {
                letters[b - 1].2 = false;
                letters[b].2 = true;
                return true;
            }
        }
        // The first word's last letter belongs at the start of the second.
        let tail = first.chars().last().unwrap_or(' ');
        if one_element(tail) {
            let moved = format!("{tail}{second}");
            if moved == first[..first.len() - 1] && is_plausible_callsign(&moved) {
                letters[b - 2].2 = true;
                letters[b - 1].2 = false;
                return true;
            }
        }
    }
    false
}

/// Two sendings of a call read as one word: "K9MXTEIK9DXD" for "K9DXTE
/// K9DXTE". Near the noise the word gap between them can read as a letter
/// gap, or a noise dit can fill it, and then neither is a sending the shared
/// read can use. A word that splits into two parts that each have a digit,
/// are about the same length and spell much the same is split there; a lone
/// E, I, T or S between them is the noise in the gap and is dropped.
fn split_run_together(letters: &mut Vec<Letter>) {
    for _ in 0..8 {
        if !split_one_run(letters) {
            break;
        }
    }
}

fn split_one_run(letters: &mut Vec<Letter>) -> bool {
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut first = 0;
    for (k, l) in letters.iter().enumerate() {
        if l.2 || k + 1 == letters.len() {
            words.push((first, k));
            first = k + 1;
        }
    }
    let digit = |w: &[Letter]| w.iter().any(|l| l.0.is_ascii_digit());
    for (a, b) in words {
        let n = b + 1 - a;
        if n < 2 * REPEAT_MIN_LETTERS
            || letters[a..=b]
                .iter()
                .filter(|l| l.0.is_ascii_digit())
                .count()
                < 2
        {
            continue;
        }
        // How alike the parts are (matched letters, the same first letter,
        // closer lengths), the gap at the split in bins, the first part's
        // last letter, and the noise letter dropped, if any.
        type Split = ((usize, bool, usize), usize, usize, Option<usize>);
        let mut best: Option<Split> = None;
        for k in a + REPEAT_MIN_LETTERS - 1..b {
            for drop in [false, true] {
                let s = k + 1 + usize::from(drop);
                if s > b || (drop && !matches!(letters[k + 1].0, 'E' | 'I' | 'T' | 'S')) {
                    continue;
                }
                let (one, two) = (&letters[a..=k], &letters[s..=b]);
                if two.len() < REPEAT_MIN_LETTERS
                    || one.len().abs_diff(two.len()) > 2
                    || !digit(one)
                    || !digit(two)
                {
                    continue;
                }
                let Some((matched, _)) = line_up(one, two) else {
                    continue;
                };
                if 2 * matched < one.len().min(two.len()) + 1 {
                    continue;
                }
                let gap = letters[s].4.saturating_sub(letters[k].1);
                let alike = (
                    matched,
                    one[0].0 == two[0].0,
                    usize::MAX - one.len().abs_diff(two.len()),
                );
                let cand = (alike, gap, k, drop.then_some(k + 1));
                if best.is_none_or(|b| (cand.0, cand.1) > (b.0, b.1)) {
                    best = Some(cand);
                }
            }
        }
        if let Some((_, _, k, drop)) = best {
            letters[k].2 = true;
            if let Some(d) = drop {
                letters.remove(d);
            }
            return true;
        }
    }
    false
}

/// A word must have this many letters, one of them a digit, to be taken for
/// a sending of a call.
const REPEAT_MIN_LETTERS: usize = 3;
/// A call's sending, in dits: longer reads have run two words together.
const REPEAT_LONGEST_DITS: f64 = 110.0;
/// Letters a read must share with the reference to be another sending.
const REPEAT_MIN_MATCHED: usize = 2;
/// Room read before and after the reference sending, in dits: a missed or
/// split-off letter at either end, and the gap the reader ends a word on.
const REPEAT_BEFORE_DITS: f64 = 10.0;
const REPEAT_AFTER_DITS: f64 = 14.0;
/// Words of the shared read closer than this, in dits, are one call.
const REPEAT_SPLIT_DITS: f64 = 5.5;
/// Each sending may move this many bins to fit the shared read, for this
/// many rounds.
const REPEAT_SHIFT_BINS: usize = 3;
const REPEAT_SHIFT_ROUNDS: usize = 3;
/// A sending whose own best read beats the shared one by more than this
/// (log-likelihood) keys another way.
const REPEAT_DISAGREE: f64 = 15.0;

/// Two sendings found by their keying have at least this much in common, from
/// 0 to 1.
const ECHO_LEAST: f64 = 0.25;
/// Places tried, the most alike first.
const ECHOES: usize = 4;
/// Gap between two words, in dits.
const WORD_GAP_DITS: usize = 7;
const SHORTEST_ECHO_DITS: usize = 30;

/// Where the keying is followed by the same keying after a word gap: the first
/// bin, the length, and how many bins later it comes again.
///
/// A deep fade breaks a call so badly that its two sendings no longer spell
/// alike, and in other places each time. The keying still tells: where both
/// are heard, they go up and down together.
fn echoes(keyed: &Keyed) -> Vec<(usize, usize, usize)> {
    let n = keyed.len();
    let half = BINS_PER_DIT / 2;
    // From -1, surely up, to 1, surely down. Near 0 nothing is known.
    let down: Vec<f64> = (0..n)
        .map(|t| {
            let (a, b) = (t.saturating_sub(half), (t + half).min(n));
            (keyed.mark(a, b) / 2.0).tanh()
        })
        .collect();
    let sums = |of: &dyn Fn(usize) -> f64, len: usize| {
        let mut out = Vec::with_capacity(len + 1);
        out.push(0.0);
        for t in 0..len {
            out.push(out[t] + of(t));
        }
        out
    };
    let own = sums(&|t| down[t], n);
    let square = sums(&|t| down[t] * down[t], n);
    let gap = WORD_GAP_DITS * BINS_PER_DIT;
    let shortest = SHORTEST_ECHO_DITS * BINS_PER_DIT;
    let longest = (REPEAT_LONGEST_DITS * BINS_PER_DIT as f64) as usize;
    let mut found: Vec<(f64, usize, usize, usize)> = Vec::new();
    for core in shortest..=longest {
        let lag = core + gap;
        if n < lag + core {
            break;
        }
        let both = sums(&|t| down[t] * down[t + lag], n - lag);
        let mut best = (ECHO_LEAST, 0usize);
        for at in 0..=n - lag - core {
            let of = |sums: &[f64], from: usize| sums[from + core] - sums[from];
            let len = core as f64;
            let (a, b) = (of(&own, at) / len, of(&own, at + lag) / len);
            let spread = |mean: f64, from: usize| of(&square, from) / len - mean * mean;
            // Silence is alike too, but has no ups and downs.
            let ups = (spread(a, at) * spread(b, at + lag)).sqrt().max(0.1);
            let alike = (of(&both, at) / len - a * b) / ups;
            if alike > best.0 {
                best = (alike, at);
            }
        }
        if best.0 > ECHO_LEAST {
            found.push((best.0, best.1, core, lag));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<(usize, usize, usize)> = Vec::new();
    for (_, at, core, lag) in found {
        let near = |o: &(usize, usize, usize)| o.0.abs_diff(at) < 8 && o.2.abs_diff(lag) < 8;
        if out.len() < ECHOES && !out.iter().any(near) {
            out.push((at, core, lag));
        }
    }
    out
}

/// Whether a shared read is one word that was sent twice: the word and the gap
/// after it fill the time from one sending to the next, and neither sending
/// keys another word.
fn is_echo(word: &[Letter], members: &[usize], keyed: &Keyed, tree: &Tree) -> bool {
    let (lo, hi) = (word[0].4, word[word.len() - 1].1);
    let &[first, second] = members else {
        return false;
    };
    let gap = (second.abs_diff(first) as f64 - (hi - lo) as f64) / BINS_PER_DIT as f64;
    if !(ECHO_GAP_DITS.0..=ECHO_GAP_DITS.1).contains(&gap) {
        return false;
    }
    let from = lo.saturating_sub(BINS_PER_DIT);
    let span = hi + BINS_PER_DIT - from;
    let shared = read_bins(
        span,
        |a, b| {
            members
                .iter()
                .map(|m| keyed.mark(m + from + a, m + from + b))
                .sum()
        },
        tree,
    );
    members.iter().all(|m| {
        let at = m + from;
        let on = |marks: &[(usize, usize)]| -> f64 {
            marks.iter().map(|m| keyed.mark(at + m.0, at + m.1)).sum()
        };
        let own = read_bins(span, |a, b| keyed.mark(at + a, at + b), tree);
        let cost = on(&own.marks) - on(&shared.marks);
        cost <= ECHO_DISAGREE
    })
}

/// The gap a sender leaves between two sendings of a word, in dits.
const ECHO_GAP_DITS: (f64, f64) = (5.0, 9.0);
/// [`REPEAT_DISAGREE`] for sendings in a deep fade. The one that is heard
/// decides a letter, and the other one fits its own noise better.
const ECHO_DISAGREE: f64 = 40.0;

/// Line two reads of one call up letter by letter. The number of letters
/// that match, and how many bins later the other read sits (the median over
/// its matching letters).
fn line_up(mine: &[Letter], theirs: &[Letter]) -> Option<(usize, i64)> {
    let (m, t) = (mine.len(), theirs.len());
    let mut cost = vec![vec![0usize; t + 1]; m + 1];
    for (i, row) in cost.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in cost[0].iter_mut().enumerate().take(t + 1) {
        *cell = j;
    }
    for i in 1..=m {
        for j in 1..=t {
            let same = usize::from(mine[i - 1].0 != theirs[j - 1].0);
            cost[i][j] = (cost[i - 1][j] + 1)
                .min(cost[i][j - 1] + 1)
                .min(cost[i - 1][j - 1] + same);
        }
    }
    let (mut i, mut j) = (m, t);
    let mut offsets = Vec::new();
    while i > 0 && j > 0 {
        let same = usize::from(mine[i - 1].0 != theirs[j - 1].0);
        if cost[i][j] == cost[i - 1][j - 1] + same {
            if same == 0 {
                offsets.push(theirs[j - 1].1 as i64 - mine[i - 1].1 as i64);
            }
            i -= 1;
            j -= 1;
        } else if cost[i][j] == cost[i - 1][j] + 1 {
            i -= 1;
        } else {
            j -= 1;
        }
    }
    if offsets.is_empty() {
        return None;
    }
    offsets.sort_unstable();
    Some((offsets.len(), offsets[offsets.len() / 2]))
}

/// The word of a shared read that sits most on the reference sending, with
/// any word just a long letter gap away: near the noise the reader often
/// splits a call's last E or T off ("K9DXT E"). Its first and last letter.
fn word_on_core(read: &Read, before: usize, core: usize) -> Option<(usize, usize)> {
    let d = BINS_PER_DIT as f64;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut first = 0;
    for (k, l) in read.letters.iter().enumerate() {
        if l.2 || k + 1 == read.letters.len() {
            spans.push((first, k));
            first = k + 1;
        }
    }
    let on_core = |&(a, b): &(usize, usize)| {
        let (lo, hi) = (read.letters[a].4, read.letters[b].1);
        hi.min(before + core).saturating_sub(lo.max(before))
    };
    let mut pick = (0..spans.len()).max_by_key(|&k| on_core(&spans[k]))?;
    if on_core(&spans[pick]) == 0 {
        return None;
    }
    let split = (REPEAT_SPLIT_DITS * d) as usize;
    let (mut a, mut b) = spans[pick];
    while pick + 1 < spans.len() && read.letters[spans[pick + 1].0].4 < read.letters[b].1 + split {
        pick += 1;
        b = spans[pick].1;
    }
    while a > 0 && read.letters[a].4 < read.letters[a - 1].1 + split {
        a = spans.iter().find(|w| w.1 == a - 1).map_or(a, |w| w.0);
    }
    Some((a, b))
}

/// Read a call sent several times as one: each sending's marks are scored
/// together, so a letter the noise broke in one sending is held by the
/// others. Near the noise every sending of "K9DXTE" breaks somewhere
/// ("K9DXD", "K9MXT", "K9DOTE"), but rarely in the same place, and the
/// evidence of four sendings read as one is worth about 6 dB.
///
/// A word read with a digit is taken as one sending. Other words that spell
/// much the same are the other sendings, lined up by their matching letters
/// and then to the bin by the shared read. All are read again as one, with
/// a letter's room either side for a letter every read missed. The new read
/// replaces them only when it is a plausible call close to most of their
/// reads; a sending that keys another way is dropped first.
fn combine_repeats(letters: &mut Vec<Letter>, keyed: &Keyed, tree: &Tree) -> bool {
    let d = BINS_PER_DIT as f64;
    let n = keyed.len();
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut first = 0;
    for (k, l) in letters.iter().enumerate() {
        if l.2 || k + 1 == letters.len() {
            words.push((first, k));
            first = k + 1;
        }
    }
    let spelled =
        |&(a, b): &(usize, usize)| -> String { letters[a..=b].iter().map(|l| l.0).collect() };
    let longest = (REPEAT_LONGEST_DITS * d) as usize;
    let row_words: Vec<String> = words.iter().map(spelled).collect();
    let mut sendings: Vec<(usize, usize)> = words
        .iter()
        .copied()
        .filter(|w| {
            let t = spelled(w);
            t.len() >= REPEAT_MIN_LETTERS
                && t.chars().any(|c| c.is_ascii_digit())
                && letters[w.1].1 - letters[w.0].4 <= longest
        })
        .collect();
    // Strongest first: it is the reference the others are lined up with.
    let evidence = |w: &(usize, usize)| -> f64 { letters[w.0..=w.1].iter().map(|l| l.3).sum() };
    sendings.sort_by(|a, b| evidence(b).total_cmp(&evidence(a)));
    // Spans of sendings already read together, and of those whose letters
    // the shared read replaces.
    let mut taken: Vec<(usize, usize)> = Vec::new();
    let mut replaced: Vec<(usize, usize)> = Vec::new();
    let mut combined = false;
    let mut blocks: Vec<Vec<Letter>> = Vec::new();
    // Where a sending starts, how long it is, and how many bins later each of
    // the others comes.
    let mut places: Vec<(usize, usize, Vec<i64>)> = Vec::new();
    for reference in sendings {
        let mine = &letters[reference.0..=reference.1];
        // Each sending: how well it matches, and how many bins after the
        // reference it sits.
        let mut found: Vec<(usize, i64)> = Vec::new();
        for w in &words {
            let theirs = &letters[w.0..=w.1];
            if w.0 == reference.0 {
                found.push((usize::MAX, 0));
            } else if let Some(m) = line_up(mine, theirs) {
                if m.0 >= REPEAT_MIN_MATCHED.max(mine.len() / 2) {
                    found.push(m);
                }
            }
        }
        found.sort_by_key(|x| std::cmp::Reverse(x.0));
        // The reference read may have missed a letter at either end, or
        // split one off: read a letter's room either side, and keep the
        // word that sits on the reference.
        let (ref_lo, ref_hi) = (mine[0].4, mine[mine.len() - 1].1);
        let offsets = found.iter().map(|f| f.1).collect();
        places.push((ref_lo, ref_hi - ref_lo, offsets));
    }
    let spelled_alike = places.len();
    if keyed.weak {
        let found = echoes(keyed).into_iter();
        places.extend(found.map(|(at, core, lag)| (at, core, vec![0, lag as i64])));
    }
    for (number, (ref_lo, core, offsets)) in places.into_iter().enumerate() {
        let by_keying = number >= spelled_alike;
        let before = (REPEAT_BEFORE_DITS * d) as usize;
        let Some(lo) = ref_lo.checked_sub(before) else {
            continue;
        };
        let span = core + before + (REPEAT_AFTER_DITS * d) as usize;
        let free = |at: usize| {
            let (a, b) = (at + before, at + before + core);
            taken.iter().all(|&(x, y)| b <= x || y <= a)
        };
        let mut members: Vec<usize> = Vec::new();
        for offset in offsets {
            let at = lo as i64 + offset;
            if at < 0 || at as usize + span > n {
                continue;
            }
            let at = at as usize;
            let clear = members.iter().all(|&m| at.abs_diff(m) > core);
            if clear && free(at) {
                members.push(at);
            }
        }
        if members.len() < 2 || members[0] != lo {
            continue;
        }
        let on = |at: usize, marks: &[(usize, usize)]| -> f64 {
            marks.iter().map(|m| keyed.mark(at + m.0, at + m.1)).sum()
        };
        let mut rounds = 0;
        let read = loop {
            let read = read_bins(
                span,
                |a, b| members.iter().map(|&at| keyed.mark(at + a, at + b)).sum(),
                tree,
            );
            // Line each sending up with the shared read to the bin: the
            // letters alone can leave it a bin or two off, which smears dits.
            let mut moved = false;
            if rounds < REPEAT_SHIFT_ROUNDS {
                rounds += 1;
                for member in members.iter_mut().skip(1) {
                    let at = *member;
                    let mut best = (on(at, &read.marks), at);
                    for cand in at.saturating_sub(REPEAT_SHIFT_BINS)..=at + REPEAT_SHIFT_BINS {
                        if cand + span > n {
                            continue;
                        }
                        let v = on(cand, &read.marks);
                        if v > best.0 {
                            best = (v, cand);
                        }
                    }
                    if best.1 != at {
                        *member = best.1;
                        moved = true;
                    }
                }
            }
            if moved {
                continue;
            }
            // A sending that keys another way disagrees with the shared read
            // far more than noise makes a true sending disagree: drop the
            // worst until none does.
            let mut worst = (f64::NEG_INFINITY, 0usize);
            for (k, &at) in members.iter().enumerate().skip(1) {
                let own = read_bins(span, |a, b| keyed.mark(at + a, at + b), tree);
                let cost = on(at, &own.marks) - on(at, &read.marks);
                if cost > worst.0 {
                    worst = (cost, k);
                }
            }
            if worst.0 > REPEAT_DISAGREE && members.len() > 2 {
                members.remove(worst.1);
                continue;
            }
            break read;
        };
        let Some((a, b)) = word_on_core(&read, before, core) else {
            continue;
        };
        if by_keying && !is_echo(&read.letters[a..=b], &members, keyed, tree) {
            continue;
        }
        let word = &read.letters[a..=b];
        let (w_lo, w_hi) = (word[0].4, word[word.len() - 1].1);
        let call: String = word.iter().map(|l| l.0).collect();
        let reads: Vec<String> = members
            .iter()
            .map(|&at| {
                letters
                    .iter()
                    .filter(|l| l.1 > at + w_lo && l.4 < at + w_hi)
                    .map(|l| l.0)
                    .collect()
            })
            .collect();
        if !is_plausible_callsign(&call) {
            continue;
        }
        // Most reads should be the call or near it; one far off may be
        // another word that happened to share letters.
        let near = reads
            .iter()
            .filter(|r| levenshtein(&call, r) <= 2 + usize::from(call.len() > 4))
            .count();
        if 2 * near < members.len() {
            continue;
        }
        // A sending already read as a call stands on its own evidence. Two
        // sendings that read the same call agree independently, which is
        // worth more than the shared read: keep them and drop the merge.
        let formed = |r: &String| {
            r.len() >= REPEAT_MIN_LETTERS
                && r.chars().any(|c| c.is_ascii_digit())
                && is_plausible_callsign(r)
        };
        let twice_in_row =
            |r: &String| formed(r) && row_words.iter().filter(|w| *w == r).count() >= 2;
        let agree = reads
            .iter()
            .enumerate()
            .any(|(k, r)| formed(r) && *r != call && reads[k + 1..].contains(r));
        if agree {
            continue;
        }
        for &at in &members {
            taken.push((at + w_lo, at + w_hi));
        }
        combined = true;
        // The shared read is one copy, however many sendings went into it:
        // writing it into each would hand the confirmation rule copies that
        // are not independent, and spell a bust the same way every time. Two
        // halves of the sendings, read apart, are independent, so when both
        // spell the call it is two copies.
        let half_reads = |half: usize| -> Option<String> {
            let part: Vec<usize> = members.iter().copied().skip(half).step_by(2).collect();
            if part.len() == 1 {
                return Some(reads[half].clone());
            }
            let r = read_bins(
                span,
                |a, b| part.iter().map(|&at| keyed.mark(at + a, at + b)).sum(),
                tree,
            );
            let (a, b) = word_on_core(&r, before, core)?;
            Some(r.letters[a..=b].iter().map(|l| l.0).collect())
        };
        let halves_agree = (0..2).all(|h| half_reads(h).as_deref() == Some(call.as_str()));
        let wanted = 1 + usize::from(halves_agree);
        // Sendings that read the call on their own hold it already. The rest
        // goes into the other sendings, from the reference on, except one
        // that reads as a call the row holds twice: that is never overwritten.
        let have = reads.iter().filter(|r| **r == call).count();
        let open = (0..members.len()).filter(|&k| !twice_in_row(&reads[k]));
        for k in open.take(wanted.saturating_sub(have)) {
            let at = members[k];
            replaced.push((at + w_lo, at + w_hi));
            let last = word.len() - 1;
            blocks.push(
                word.iter()
                    .enumerate()
                    .map(|(k, l)| (l.0, l.1 + at, k == last, l.3, l.4 + at))
                    .collect(),
            );
        }
    }
    if blocks.is_empty() {
        return combined;
    }
    let inside = |l: &Letter| replaced.iter().any(|&(a, b)| l.1 > a && l.4 < b);
    let mut out: Vec<Letter> = letters.iter().copied().filter(|l| !inside(l)).collect();
    let starts: Vec<usize> = blocks.iter().map(|b| b[0].4).collect();
    for block in blocks {
        out.extend(block);
    }
    out.sort_by_key(|l| l.1);
    for k in 1..out.len() {
        if starts.contains(&out[k].4) {
            out[k - 1].2 = true;
        }
    }
    *letters = out;
    combined
}

/// Drop the weak words at both ends.
fn trim_edges(letters: &[Letter]) -> Vec<Letter> {
    let mut words: Vec<&[Letter]> = Vec::new();
    let mut start = 0;
    for (k, l) in letters.iter().enumerate() {
        if l.2 || k + 1 == letters.len() {
            words.push(&letters[start..=k]);
            start = k + 1;
        }
    }
    let strong = |w: &&[Letter]| w.iter().any(|l| l.3 >= EDGE_EVIDENCE);
    let first = words.iter().position(strong);
    let last = words.iter().rposition(strong);
    match (first, last) {
        (Some(a), Some(b)) => words[a..=b].concat(),
        _ => Vec::new(),
    }
}

/// Drop letters at both ends that have only a small part of the evidence that
/// keying at the level near them gives. When the phase is known, noise at that
/// phase is read as letters for a second or so after the station stops.
fn trim_faint(letters: &mut Vec<Letter>, keyed: &Keyed) {
    let faint = |l: &Letter| {
        let code = encode_morse(&l.0.to_string());
        let down: f64 = code.chars().map(|e| if e == '-' { 3.0 } else { 1.0 }).sum();
        let ms = down * BINS_PER_DIT as f64 * keyed.bin_ms;
        let amp = keyed.lv.at((l.1 + l.4) as f64 * keyed.bin_ms / 2.0);
        l.3 < FAINT_PART * amp * amp * ms / keyed.lv.noise
    };
    while letters.last().is_some_and(faint) {
        letters.pop();
    }
    let first = letters.iter().position(|l| !faint(l)).unwrap_or(0);
    letters.drain(..first);
}

/// See [`trim_faint`]. Noise gives less than a fifth of it.
const FAINT_PART: f64 = 0.3;

/// Read a weak carrier letter by letter. `None` when there is too little
/// audio or no keyed level stands above the noise.
pub(crate) fn letter_read_real(
    samples: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    speed: SpeedRange,
    fading_only: bool,
) -> Option<LetterRead> {
    letter_read(
        &Baseband::real(samples, sample_rate, freq_hz),
        speed,
        fading_only,
    )
}

pub(crate) fn letter_read_iq(
    i: &[f32],
    q: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    speed: SpeedRange,
    fading_only: bool,
) -> Option<LetterRead> {
    letter_read(
        &Baseband::iq(i, q, sample_rate, freq_hz),
        speed,
        fading_only,
    )
}

/// A letter read, and whether repeated sendings of a call were read as one.
/// The text then holds that call once, as one copy, though the read had the
/// evidence of every sending.
pub(crate) struct LetterRead {
    pub decoded: DecodedStream,
    pub combined: bool,
    /// The signal fades, and was read with weak marks allowed.
    pub fades: bool,
    /// The signal is near the noise, and its phase holds from mark to mark.
    pub held: bool,
    /// How well the carrier's phase holds from mark to mark, up to 1.
    pub agreement: f64,
}

/// How far the carrier lies from the tone it was read at, in hertz, within
/// [`TONE_STEP_HZ`]: the turn that lines the marks near each other up best.
fn own_tone(keyed: &Keyed, marks: &[(usize, usize)]) -> f32 {
    let heard: Vec<(f64, (f64, f64))> = marks
        .iter()
        .map(|&(a, b)| ((a + b) as f64 * keyed.bin_ms / 2.0, keyed.phasor(a, b)))
        .collect();
    let mut best = (f64::NEG_INFINITY, 0.0);
    for step in -10..=10 {
        let hz = f64::from(step) * f64::from(TONE_STEP_HZ) / 10.0;
        let turn = std::f64::consts::TAU * hz / 1_000.0;
        let mut fit = 0.0;
        for (k, &(at, z)) in heard.iter().enumerate() {
            for &(later, w) in &heard[k + 1..] {
                let apart = later - at;
                if apart > 2.0 * PHASE_MS {
                    break;
                }
                let (sin, cos) = (turn * apart).sin_cos();
                let (re, im) = (w.0 * z.0 + w.1 * z.1, w.1 * z.0 - w.0 * z.1);
                fit += re * cos + im * sin;
            }
        }
        if fit > best.0 {
            best = (fit, hz);
        }
    }
    best.1 as f32
}

/// The speed at which these letters were keyed, in words per minute, from how
/// long each lasted. A pass at a speed that is somewhat too high fits the noise
/// at every edge a little better, so the best score is often up to 17 % fast.
fn own_speed(letters: &[Letter], bin_ms: f64, wpm: f32) -> f32 {
    let (mut bins, mut dits) = (0.0, 0.0);
    for l in letters.iter().filter(|l| l.3 >= EDGE_EVIDENCE) {
        let keyed = encode_morse(&l.0.to_string());
        let marks: f64 = keyed
            .chars()
            .map(|e| if e == '-' { 3.0 } else { 1.0 })
            .sum();
        dits += marks + keyed.len() as f64 - 1.0;
        bins += (l.1 - l.4) as f64;
    }
    if dits < OWN_SPEED_DITS {
        return wpm;
    }
    (1_200.0 * dits / (bins * bin_ms)) as f32
}

/// Dits of letters needed to tell the speed by.
const OWN_SPEED_DITS: f64 = 30.0;

fn letter_read(bb: &Baseband, speed_range: SpeedRange, fading_only: bool) -> Option<LetterRead> {
    let lv = levels(bb)?;
    let mut tree = Tree::new(IN_CALLS);
    let pass = |wpm: f32, offset: f32, weak: bool, tree: &Tree| {
        let bin_ms = 1_200.0 / f64::from(wpm) / BINS_PER_DIT as f64;
        let bins = bb.bins(bin_ms, offset);
        let keyed = Keyed::new(&bins, bin_ms, &lv, weak);
        (
            read_bins(keyed.len(), |a, b| keyed.mark(a, b), tree),
            bin_ms,
        )
    };
    // Speed first at the detector's tone, then the tone near that speed.
    let mut speeds = Vec::new();
    let mut wpm = SLOWEST_WPM;
    while wpm < FASTEST_WPM {
        if speed_range.contains(wpm) {
            speeds.push(wpm);
        }
        wpm *= WPM_STEP;
    }
    if let Some(center) = speed_range.center() {
        speeds.push(center);
    }
    let best_speed = |weak: bool| {
        let mut best: Option<(Read, f64, f32)> = None;
        for &wpm in &speeds {
            let (read, bin_ms) = pass(wpm, 0.0, weak, &tree);
            if best.as_ref().is_none_or(|b| read.score > b.0.score) {
                best = Some((read, bin_ms, wpm));
            }
        }
        best
    };
    let mut best = best_speed(false);
    let (steady, speed) = best.as_ref().map(|b| (b.0.score, b.2))?;
    let (allowed, _) = pass(speed, 0.0, true, &tree);
    let letters = allowed.letters.len().max(1) as f64;
    let (each, gain) = (steady / letters, (allowed.score - steady) / letters);
    let mut fades = false;
    if gain > FADING_GAIN.max(FADING_EDGE * each * each) {
        let weak = best_speed(true);
        if weak.as_ref().is_some_and(|b| sends_dahs(&b.0.letters)) {
            fades = true;
            best = weak;
        }
    }
    let faint = each < FAINT_LETTER;
    let slow = lv.slow_fade;
    if fading_only && !fades && !faint && !slow {
        return None;
    }
    if !faint {
        tree = Tree::new(&[IN_CALLS, IN_TEXT].concat());
        if let Some((_, _, wpm)) = best {
            let (read, bin_ms) = pass(wpm, 0.0, fades, &tree);
            best = Some((read, bin_ms, wpm));
        }
    }
    // The letters tell the speed more closely than the scores do, as long as
    // the signal stands above the noise in the loud part of its fade.
    if let Some((read, bin_ms, wpm)) = best.as_ref().filter(|_| fades) {
        let closer = own_speed(&read.letters, *bin_ms, *wpm);
        if speed_range.contains(closer) {
            let (read, bin_ms) = pass(closer, 0.0, fades, &tree);
            best = Some((read, bin_ms, closer));
        }
    }
    let speed = best.as_ref()?.2;
    let mut tone = 0.0f32;
    for step in -TONE_STEPS..=TONE_STEPS {
        if step == 0 {
            continue;
        }
        let (read, bin_ms) = pass(speed, step as f32 * TONE_STEP_HZ, fades, &tree);
        if best.as_ref().is_none_or(|b| read.score > b.0.score) {
            best = Some((read, bin_ms, speed));
            tone = step as f32 * TONE_STEP_HZ;
        }
    }
    let (mut read, bin_ms, wpm) = best?;
    // The marks read so far tell the carrier's phase, and the tone to a small
    // part of a hertz. That is worth 1 to 2 dB near the noise, if the phase
    // holds from mark to mark. If it does not, this reads worse and is left.
    let closer = tone
        + own_tone(
            &Keyed::new(&bb.bins(bin_ms, tone), bin_ms, &lv, fades),
            &read.marks,
        );
    let closer_bins = bb.bins(bin_ms, closer);
    let mut keyed = Keyed::new(&closer_bins, bin_ms, &lv, fades);
    let track = PhaseTrack::new(&keyed, &read.marks);
    let agreement = track.agreement(&keyed, &read.marks);
    let bins = bb.bins(bin_ms, tone);
    if agreement > PHASE_AGREEMENT {
        keyed.phase = Some(track);
        read = read_bins(keyed.len(), |a, b| keyed.mark(a, b), &tree);
    } else {
        if fading_only && !fades && !slow {
            return None;
        }
        keyed = Keyed::new(&bins, bin_ms, &lv, fades);
    }
    let mut letters = trim_edges(&read.letters);
    if keyed.phase.is_some() {
        trim_faint(&mut letters, &keyed);
    }
    if letters.is_empty() {
        return None;
    }
    split_run_together(&mut letters);
    let combined = combine_repeats(&mut letters, &keyed, &tree);
    mend_slipped_repeat(&mut letters);
    let mut text = String::new();
    let mut chars = Vec::new();
    let last = letters.len() - 1;
    for (k, &(ch, end, word, _, _)) in letters.iter().enumerate() {
        let time_sec = (end as f64 * bin_ms / 1_000.0) as f32;
        text.push(ch);
        chars.push(TimedChar { ch, time_sec });
        if word && k != last {
            text.push(' ');
            chars.push(TimedChar { ch: ' ', time_sec });
        }
    }
    let evidence = letters.iter().map(|l| l.3).sum::<f64>() / letters.len() as f64;
    let confidence = ((evidence - CONFIDENT_FROM) / CONFIDENT_SPAN).clamp(0.0, 0.95) as f32;
    // Keyed amplitude against noise in 500 Hz (noise is per 1 kHz of bins).
    let snr_db = (10.0 * (lv.amp * lv.amp / lv.noise).log10() + 3.0) as f32;
    Some(LetterRead {
        decoded: DecodedStream {
            text,
            wpm,
            snr_db,
            confidence,
            chars,
        },
        combined,
        fades: fades || slow,
        held: faint && keyed.phase.is_some(),
        agreement,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{render_audio, Station};

    fn in_500(db: f32) -> f32 {
        db - 10.0 * (4_000.0f32 / 500.0).log10()
    }

    #[test]
    fn reads_a_call_four_db_under_the_noise_in_500_hz() {
        let mut copied = 0;
        for seed in 0..4u64 {
            let mut st = Station::new("CQ DE W1AMXY W1AMXY K", 1_200.0, 22.0, in_500(-4.0));
            st.seed = seed + 1;
            st.start_sec = 0.25;
            let audio = render_audio(&[st], 8_000, 12.0, 0.02, 40 + 2 * seed);
            let read = letter_read_real(&audio, 8_000, 1_200.0, SpeedRange::ANY, false)
                .unwrap()
                .decoded;
            if read.text.contains("W1AMXY") {
                copied += 1;
            }
        }
        assert!(copied >= 3, "copied {copied}/4");
    }

    #[test]
    fn reads_the_signs_of_plain_text() {
        let text = "= NOW HERE, AND THERE. +";
        let st = Station::new(text, 750.0, 20.0, 20.0);
        let audio = render_audio(&[st], 8_000, 20.0, 0.02, 3);
        let read = letter_read_real(&audio, 8_000, 750.0, SpeedRange::ANY, false).unwrap();
        assert_eq!(read.decoded.text, text);
    }

    #[test]
    fn reads_a_paddle_fist_and_iq() {
        let mut st = Station::new("CQ DE N0CALL N0CALL K", 300.0, 24.0, in_500(-2.0));
        st.fist = crate::generate::Fist::Paddle;
        st.seed = 7;
        st.start_sec = 0.4;
        let audio = render_audio(std::slice::from_ref(&st), 8_000, 12.0, 0.02, 91);
        let read = letter_read_real(&audio, 8_000, 300.0, SpeedRange::ANY, false)
            .unwrap()
            .decoded;
        assert!(read.text.contains("N0CALL"), "{:?}", read.text);
        let (i, q) = crate::generate::render_iq(&[st], 8_000, 12.0, 0.02, 93);
        let read = letter_read_iq(&i, &q, 8_000, 300.0, SpeedRange::ANY, false)
            .unwrap()
            .decoded;
        assert!(read.text.contains("N0CALL"), "{:?}", read.text);
    }

    /// Scored over four calls and four fade phases, so the result does not
    /// hang on where one call's letters fall in the fade.
    #[test]
    fn follows_a_fade_through_its_trough() {
        let mut copied = 0;
        let mut rows = 0;
        for call in ["W1AMXY", "K1ABC", "N0CALL", "K8AXLR"] {
            for seed in 0..10u64 {
                let text = format!("CQ DE {call} {call} K");
                let mut st = Station::new(&text, 900.0, 20.0, in_500(2.0));
                st.seed = seed + 1;
                st.start_sec = 0.3;
                st.qsb_hz = 0.4;
                st.qsb_depth = 0.75;
                st.qsb_phase = seed as f32 * std::f32::consts::FRAC_PI_2;
                let audio = render_audio(&[st], 8_000, 12.0, 0.02, 60 + 2 * seed);
                let read = letter_read_real(&audio, 8_000, 900.0, SpeedRange::ANY, false)
                    .unwrap()
                    .decoded;
                rows += 1;
                // One level for the whole copy reads none of these.
                if read.text.contains(call) {
                    copied += 1;
                }
            }
        }
        // Today 16 of 40; the bound keeps that from getting worse.
        assert!(copied * 40 >= rows * 14, "copied {copied}/{rows}");
    }

    /// A call at -6 dB in 500 Hz, sent twice in each of three CQs. Every
    /// sending reads with a letter or two wrong; read as one they spell the
    /// call. The shared read is written once per group of sendings, not into
    /// every sending, so a bust the merge settles on is not copied into every
    /// sending. Scored over six calls and six speeds, so the result does not
    /// hang on one call's letters: today 35 of 36 rows copy the call and one
    /// repeats a bust, and the bounds below keep that from getting worse.
    #[test]
    fn a_call_sent_six_times_is_read_as_one() {
        let calls = ["K9DXTE", "K1ABC", "W9AXYZ", "N2ABCD", "K6ABCD", "K8AXLR"];
        let mut copied = 0;
        let mut echoed_rows = 0;
        let mut rows = 0;
        for call in calls {
            let text = format!(
                "CQ CQ DE {call} {call} K CQ CQ DE {call} {call} K CQ CQ DE {call} {call} K"
            );
            for seed in 0..6u64 {
                let wpm = 16.0 + 3.0 * seed as f32;
                let mut st = Station::new(&text, 700.0, wpm, in_500(-6.0));
                st.seed = seed;
                st.start_sec = 0.5;
                let audio = render_audio(&[st], 8_000, 900.0 / wpm + 2.0, 0.02, 99 + seed);
                let read = letter_read_real(&audio, 8_000, 700.0, SpeedRange::ANY, false)
                    .unwrap()
                    .decoded;
                let words: Vec<&str> = read.text.split(' ').collect();
                rows += 1;
                if words.contains(&call) {
                    copied += 1;
                }
                let echoed = words.iter().enumerate().any(|(k, w)| {
                    *w != call
                        && w.chars().any(|c| c.is_ascii_digit())
                        && is_plausible_callsign(w)
                        && words[k + 1..].contains(w)
                });
                if echoed {
                    echoed_rows += 1;
                    eprintln!("{call} {seed}: {:?}", read.text);
                }
            }
        }
        assert!(copied * 36 >= rows * 33, "copied {copied}/{rows}");
        assert!(echoed_rows * 12 <= rows, "echoed {echoed_rows}/{rows}");
    }

    #[test]
    fn a_fade_is_told_from_a_steady_signal_and_copied_through() {
        let mut copied = 0;
        for call in ["K1ABC", "W1AMXY", "N7AMQX"] {
            let text = format!("CQ DE {call} {call} K");
            let read = |depth: f32, snr: f32, jitter: f32, seed: u64| {
                let mut station = Station::new(&text, 750.0, 25.0, in_500(snr));
                station.qsb_hz = 0.6;
                station.qsb_depth = depth;
                station.jitter = jitter;
                station.seed = seed;
                let audio = render_audio(&[station], 8_000, 14.0, 0.02, seed + 6);
                letter_read_real(&audio, 8_000, 750.0, SpeedRange::ANY, false).unwrap()
            };
            for (snr, jitter) in [(3.0, 0.0), (10.0, 0.1), (40.0, 0.0)] {
                assert!(!read(0.0, snr, jitter, 5).fades, "{call} {snr} dB");
            }
            for seed in 5..9 {
                let faded = read(0.75, 10.0, 0.0, seed);
                assert!(faded.fades, "{call}");
                copied += faded.decoded.text.matches(call).count();
            }
        }
        assert!(copied >= 21, "{copied} of 24");
    }

    /// A call sent twice on a signal that fades, read at any speed.
    fn faded(message: &str, seed: u64, hz: f32, depth: f32) -> (f32, LetterRead) {
        const RATE: u32 = 8_000;
        let wpm = 24.0 + (seed % 7) as f32;
        let mut station = Station::new(message, 750.0, wpm, in_500(10.0));
        station.seed = seed;
        station.qsb_hz = hz;
        station.qsb_depth = depth;
        station.qsb_phase = seed as f32 * 1.7;
        let audio = render_audio(&[station], RATE, 12.0, 0.02, seed + 80);
        let read = letter_read_real(&audio, RATE, 750.0, SpeedRange::ANY, false);
        (wpm, read.expect("a copy"))
    }

    #[test]
    fn the_letters_tell_the_speed_of_a_fading_signal() {
        for seed in 1..=8 {
            let (wpm, read) = faded("CQ DE K1ABC K1ABC K", seed, 0.6, 0.75);
            let off = read.decoded.wpm / wpm - 1.0;
            assert!(off.abs() < 0.04, "{} for {wpm} WPM", read.decoded.wpm);
        }
    }

    #[test]
    fn a_phase_that_holds_reads_a_weaker_signal_and_noise_has_none() {
        let read = |text: &str, snr: f32, chirp: f32, seed: u64| {
            let mut station = Station::new(text, 750.0, 25.0, in_500(snr));
            station.seed = seed;
            station.chirp_hz = chirp;
            let audio = render_audio(&[station], 8_000, 12.0, 0.02, seed + 40);
            letter_read_real(&audio, 8_000, 750.0, SpeedRange::ANY, true)
        };
        let mut copied = 0;
        for seed in 1..=12 {
            // With `fading_only`, a steady signal is read only for its phase.
            let Some(read) = read("CQ DE K8AXLR K8AXLR K", -4.0, 0.0, seed) else {
                continue;
            };
            assert!(read.held, "{}", read.decoded.text);
            copied += usize::from(read.decoded.text.contains("K8AXLR"));
        }
        assert!(copied >= 10, "{copied} of 12");
        // A phase that moves on too fast to follow is not used.
        for seed in 1..=8 {
            assert!(read("CQ DE K8AXLR K8AXLR K", 0.0, 4.0, seed).is_none());
        }
        for seed in 1..=12 {
            let noise = read("E", -60.0, 0.0, seed);
            assert!(noise.is_none(), "{:?}", noise.map(|r| r.decoded.text));
        }
    }

    #[test]
    fn a_call_a_deep_fade_breaks_twice_is_put_together() {
        let mut whole = 0;
        for seed in 1..=12 {
            let call = ["K1ABC", "W1AMXY", "K8AXLR"][seed as usize % 3];
            let message = format!("CQ DE {call} {call} K");
            let (_, read) = faded(&message, seed, 0.6, 0.9);
            whole += usize::from(read.decoded.text.split(' ').any(|word| word == call));
        }
        assert!(whole >= 6, "{whole} of 12");
    }

    #[test]
    fn two_calls_that_are_alike_are_not_made_one() {
        let mut copied = 0;
        for seed in 1..=8 {
            let (_, read) = faded("CQ DE K1AMXR K1AMXD K", seed, 0.6, 0.75);
            let words: Vec<&str> = read.decoded.text.split(' ').collect();
            let count = |call: &str| words.iter().filter(|word| **word == call).count();
            assert!(count("K1AMXR") <= 1 && count("K1AMXD") <= 1, "{words:?}");
            copied += count("K1AMXR") + count("K1AMXD");
        }
        assert!(copied >= 10, "{copied} of 16");
    }

    #[test]
    fn a_run_of_dits_is_not_a_fading_signal() {
        let letters =
            |text: &str| -> Vec<Letter> { text.chars().map(|c| (c, 0, false, 9.0, 0)).collect() };
        assert!(sends_dahs(&letters("CQDEW1AMXY")));
        assert!(sends_dahs(&letters("R5NN5NNTU")));
        assert!(!sends_dahs(&letters("EIIHEEHEHE5SHHT")));
        assert!(!sends_dahs(&[]));
    }

    #[test]
    fn pure_noise_reads_as_little_or_nothing() {
        for seed in 0..4u64 {
            let audio = render_audio(&[], 8_000, 10.0, 0.02, 300 + 2 * seed);
            let text = letter_read_real(&audio, 8_000, 1_000.0, SpeedRange::ANY, false)
                .map(|d| d.decoded.text)
                .unwrap_or_default();
            let calls: Vec<String> = crate::callsign::extract_sending_calls(&text)
                .into_iter()
                .filter(|c| crate::callsign::is_plausible_callsign(c))
                .collect();
            assert!(calls.is_empty(), "{text:?} {calls:?}");
        }
    }
}

#[cfg(test)]
mod slip_tests {
    use super::{line_up, mend_slipped_repeat, split_run_together, Letter};

    fn letters(text: &str) -> Vec<Letter> {
        let words: Vec<&str> = text.split(' ').collect();
        let mut out = Vec::new();
        for word in &words {
            for (k, ch) in word.chars().enumerate() {
                let last = k + 1 == word.len();
                out.push((ch, out.len(), last, 10.0, out.len()));
            }
        }
        out
    }

    fn text(letters: &[Letter]) -> String {
        let mut s = String::new();
        for (k, l) in letters.iter().enumerate() {
            s.push(l.0);
            if l.2 && k + 1 < letters.len() {
                s.push(' ');
            }
        }
        s
    }

    #[test]
    fn a_word_gap_one_letter_off_is_moved_back() {
        for (read, want) in [
            // A missed E at the end of one sending, a noise dit before the next.
            ("W9AXT EW9AXTE DE K", "W9AXTE W9AXTE DE K"),
            // A T read onto the end of the first sending instead of the second.
            ("CQ TA1AMXYT A1AMXY", "CQ TA1AMXY TA1AMXY"),
        ] {
            let mut l = letters(read);
            mend_slipped_repeat(&mut l);
            assert_eq!(text(&l), want, "{read}");
        }
    }

    #[test]
    fn other_text_is_left_alone() {
        for read in [
            "K1AMXE EK1AMXR DE K",
            "CQ EK1ABC K1ABC",
            "CQ W1AMXYT T",
            "K1ABCE K1ABC",
            "TE ETE",
            "E E",
        ] {
            let mut l = letters(read);
            mend_slipped_repeat(&mut l);
            assert_eq!(text(&l), read);
        }
    }

    #[test]
    fn two_sendings_read_as_one_word_are_split() {
        for (read, want) in [
            // A noise dit filled the word gap.
            ("CQ K9MXTEIK9DXD K", "CQ K9MXTE K9DXD K"),
            // The word gap read as a letter gap.
            ("DE W1AMXYW1AMXY K", "DE W1AMXY W1AMXY K"),
            ("DE K9DXTK9DXTE K", "DE K9DXT K9DXTE K"),
        ] {
            let mut l = letters(read);
            split_run_together(&mut l);
            assert_eq!(text(&l), want, "{read}");
        }
    }

    #[test]
    fn a_long_word_that_is_not_two_sendings_stays_whole() {
        for read in [
            "CQ VP2V1AB K",
            "UR 5NN599 TU",
            "KD9ODQM9XD",
            "W1AMXYK8AXLR",
            "K1ABC",
        ] {
            let mut l = letters(read);
            split_run_together(&mut l);
            assert_eq!(text(&l), read);
        }
    }

    #[test]
    fn two_reads_line_up_on_their_matching_letters() {
        // The same call 100 bins later, read with its D as an M and its
        // last letter missed.
        let mine: Vec<Letter> = "K9DXTE"
            .chars()
            .enumerate()
            .map(|(k, c)| (c, 10 * k + 9, false, 10.0, 10 * k))
            .collect();
        let theirs: Vec<Letter> = "K9MXT"
            .chars()
            .enumerate()
            .map(|(k, c)| (c, 10 * k + 109, false, 10.0, 10 * k + 100))
            .collect();
        assert_eq!(line_up(&mine, &theirs), Some((4, 100)));
        let other: Vec<Letter> = "CQ"
            .chars()
            .enumerate()
            .map(|(k, c)| (c, k, false, 1.0, k))
            .collect();
        assert_eq!(line_up(&mine, &other), None);
    }
}
