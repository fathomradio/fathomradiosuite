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
//! loudest keying within about 0.4 s of each moment.

use crate::decode::{DecodedStream, TimedChar};
use crate::callsign::is_plausible_callsign;
use crate::morse::encode_morse;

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
    let track = if fades { moving } else { vec![amp; bins.len()] };
    (noise > 0.0 && amp > 0.0).then_some(Levels { noise, amp, track })
}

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

impl Tree {
    fn new() -> Self {
        let mut t = Self {
            kids: vec![[0, 0]],
            letter: vec![None],
            dah: vec![false],
            parent: vec![0],
        };
        for ch in "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789/?".chars() {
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
    /// Letter, end bin, whether a word gap (or silence) follows, and the
    /// evidence for the letter over silence.
    letters: Vec<Letter>,
}

/// One pass at a fixed dit length: the best spelling of the bins.
fn read_bins(bins: &[(f64, f64)], bin_ms: f64, lv: &Levels, tree: &Tree) -> Read {
    let n = bins.len();
    let mut pre = vec![(0.0f64, 0.0f64); n + 1];
    for (i, b) in bins.iter().enumerate() {
        pre[i + 1] = (pre[i].0 + b.0, pre[i].1 + b.1);
    }
    // Log-likelihood that bins a..b are one keyed mark rather than noise:
    // the summed phasor is Rician when keyed, Rayleigh when not.
    let mark = |a: usize, b: usize| -> f64 {
        let (x, y) = (pre[b].0 - pre[a].0, pre[b].1 - pre[a].1);
        let ms = (b - a) as f64 * bin_ms;
        let var = lv.noise * ms / 2.0;
        let nu = lv.at((a + b) as f64 * bin_ms / 2.0) * ms;
        -nu * nu / (2.0 * var) + ln_i0((x * x + y * y).sqrt() * nu / var)
    };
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
            for len in lo..=hi.min(t) {
                let s = t - len;
                let from = if parent == 0 {
                    root[s]
                } else {
                    gaps[at(parent, s)]
                };
                if from == none {
                    continue;
                }
                let v = from + scored[len] - cost(len, nominal, LENGTH_COST);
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
    let mut t = n;
    let mut broken = true;
    while t > 0 {
        let (node, s, how) = root_from[t];
        if how == 0 {
            broken = true;
            t = s;
            continue;
        }
        let letter = tree.letter[node].unwrap_or('?');
        let word = how == 2 || broken;
        let top = marks[at(node, s)];
        broken = false;
        let (mut node, mut end) = (node, s);
        loop {
            let start = mark_from[at(node, end)] as usize;
            let parent = tree.parent[node];
            if parent == 0 {
                t = start;
                letters.push((letter, s, word, top - root[start]));
                break;
            }
            end = gap_from[at(parent, start)] as usize;
            node = parent;
        }
    }
    letters.reverse();
    Read {
        score: root[n],
        letters,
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

type Letter = (char, usize, bool, f64);

/// A call sent twice whose word gap the reader put one letter off:
/// "KD9AXZT EKD9AZTE" for "KD9AZTE KD9AZTE". Near the noise a lone dit (E) or dah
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

/// Read a weak carrier letter by letter. `None` when there is too little
/// audio or no keyed level stands above the noise.
pub(crate) fn letter_read_real(
    samples: &[f32],
    sample_rate: u32,
    freq_hz: f32,
) -> Option<DecodedStream> {
    letter_read(&Baseband::real(samples, sample_rate, freq_hz))
}

pub(crate) fn letter_read_iq(
    i: &[f32],
    q: &[f32],
    sample_rate: u32,
    freq_hz: f32,
) -> Option<DecodedStream> {
    letter_read(&Baseband::iq(i, q, sample_rate, freq_hz))
}

fn letter_read(bb: &Baseband) -> Option<DecodedStream> {
    let lv = levels(bb)?;
    let tree = Tree::new();
    let pass = |wpm: f32, offset: f32| {
        let bin_ms = 1_200.0 / f64::from(wpm) / BINS_PER_DIT as f64;
        let bins = bb.bins(bin_ms, offset);
        (read_bins(&bins, bin_ms, &lv, &tree), bin_ms)
    };
    // Speed first at the detector's tone, then the tone near that speed.
    let mut best: Option<(Read, f64, f32)> = None;
    let mut wpm = SLOWEST_WPM;
    while wpm < FASTEST_WPM {
        let (read, bin_ms) = pass(wpm, 0.0);
        if best.as_ref().is_none_or(|b| read.score > b.0.score) {
            best = Some((read, bin_ms, wpm));
        }
        wpm *= WPM_STEP;
    }
    let speed = best.as_ref()?.2;
    for step in -TONE_STEPS..=TONE_STEPS {
        if step == 0 {
            continue;
        }
        let (read, bin_ms) = pass(speed, step as f32 * TONE_STEP_HZ);
        if best.as_ref().is_none_or(|b| read.score > b.0.score) {
            best = Some((read, bin_ms, speed));
        }
    }
    let (read, bin_ms, wpm) = best?;
    let mut letters = trim_edges(&read.letters);
    if letters.is_empty() {
        return None;
    }
    mend_slipped_repeat(&mut letters);
    let mut text = String::new();
    let mut chars = Vec::new();
    let last = letters.len() - 1;
    for (k, &(ch, end, word, _)) in letters.iter().enumerate() {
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
    Some(DecodedStream {
        text,
        wpm,
        snr_db,
        confidence,
        chars,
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
            let mut st = Station::new("CQ DE W1AW W1AW K", 1_200.0, 22.0, in_500(-4.0));
            st.seed = seed + 1;
            st.start_sec = 0.25;
            let audio = render_audio(&[st], 8_000, 12.0, 0.02, 40 + 2 * seed);
            let read = letter_read_real(&audio, 8_000, 1_200.0).unwrap();
            if read.text.contains("W1AW") {
                copied += 1;
            }
        }
        assert!(copied >= 3, "copied {copied}/4");
    }

    #[test]
    fn reads_a_paddle_fist_and_iq() {
        let mut st = Station::new("CQ DE N0CALL N0CALL K", 300.0, 24.0, in_500(-2.0));
        st.fist = crate::generate::Fist::Paddle;
        st.seed = 7;
        st.start_sec = 0.4;
        let audio = render_audio(std::slice::from_ref(&st), 8_000, 12.0, 0.02, 91);
        let read = letter_read_real(&audio, 8_000, 300.0).unwrap();
        assert!(read.text.contains("N0CALL"), "{:?}", read.text);
        let (i, q) = crate::generate::render_iq(&[st], 8_000, 12.0, 0.02, 93);
        let read = letter_read_iq(&i, &q, 8_000, 300.0).unwrap();
        assert!(read.text.contains("N0CALL"), "{:?}", read.text);
    }

    #[test]
    fn follows_a_fade_through_its_trough() {
        let mut copied = 0;
        for seed in 0..4u64 {
            let mut st = Station::new("CQ DE W1AW W1AW K", 900.0, 20.0, in_500(2.0));
            st.seed = seed + 1;
            st.start_sec = 0.3;
            st.qsb_hz = 0.4;
            st.qsb_depth = 0.75;
            let audio = render_audio(&[st], 8_000, 12.0, 0.02, 60 + 2 * seed);
            let read = letter_read_real(&audio, 8_000, 900.0).unwrap();
            // One level for the whole copy reads none of these.
            if read.text.contains("W1AW") {
                copied += 1;
            }
        }
        assert!(copied >= 3, "copied {copied}/4");
    }

    #[test]
    fn pure_noise_reads_as_little_or_nothing() {
        for seed in 0..4u64 {
            let audio = render_audio(&[], 8_000, 10.0, 0.02, 300 + 2 * seed);
            let text = letter_read_real(&audio, 8_000, 1_000.0)
                .map(|d| d.text)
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
    use super::{mend_slipped_repeat, Letter};

    fn letters(text: &str) -> Vec<Letter> {
        let words: Vec<&str> = text.split(' ').collect();
        let mut out = Vec::new();
        for word in &words {
            for (k, ch) in word.chars().enumerate() {
                let last = k + 1 == word.len();
                out.push((ch, out.len(), last, 10.0));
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
            ("W9AXZT EW9AZTE DE K", "W9AZTE W9AZTE DE K"),
            // A T read onto the end of the first sending instead of the second.
            ("CQ TA1AAWT A1AXAW", "CQ TA1AXAW TA1AXAW"),
        ] {
            let mut l = letters(read);
            mend_slipped_repeat(&mut l);
            assert_eq!(text(&l), want, "{read}");
        }
    }

    #[test]
    fn other_text_is_left_alone() {
        for read in [
            "K1AABT EK1AABE DE K",
            "CQ EK1ABC K1ABC",
            "CQ W1AAWT T",
            "K1ABCE K1ABC",
            "TE ETE",
            "E E",
        ] {
            let mut l = letters(read);
            mend_slipped_repeat(&mut l);
            assert_eq!(text(&l), read);
        }
    }
}
