//! Turn a keying envelope into text, WPM, and an in-band SNR estimate.
//!
//! The envelope is turned into mark/space runs with a centered percentile
//! threshold (so a slow fade moves the threshold with the signal). Dit length
//! is taken from the shortest cluster of gaps, which stays reliable when a
//! fist stretches a few dits.

use crate::callsign::{extract_sending_calls, is_plausible_callsign};
use crate::morse::{char_for, encode_morse, prosign_for, UNKNOWN};

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct DecodedStream {
    pub text: String,
    pub wpm: f32,
    pub snr_db: f32,
    /// How tightly the elements fit one dit and one dah. Hand fists score lower than a keyer.
    pub confidence: f32,
    /// Decoded characters with the envelope-time they were committed, in seconds.
    pub chars: Vec<TimedChar>,
}

/// Sending speeds a read may use. A live channel that has been heard for a
/// while holds its speed, so one window's fade cannot pull the dit length
/// (and with it every dit/dah call) far from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedRange {
    pub lo_wpm: f32,
    pub hi_wpm: f32,
}

impl SpeedRange {
    /// Any speed.
    pub const ANY: Self = Self {
        lo_wpm: 0.0,
        hi_wpm: f32::INFINITY,
    };

    /// Within `spread` (0.15 is 15%) of `wpm` either way.
    #[must_use]
    pub fn around(wpm: f32, spread: f32) -> Self {
        if !(wpm.is_finite() && wpm > 0.0) {
            return Self::ANY;
        }
        Self {
            lo_wpm: wpm / (1.0 + spread),
            hi_wpm: wpm * (1.0 + spread),
        }
    }

    #[must_use]
    pub fn is_any(&self) -> bool {
        self.lo_wpm <= 0.0 && self.hi_wpm.is_infinite()
    }

    #[must_use]
    pub fn contains(&self, wpm: f32) -> bool {
        (self.lo_wpm..=self.hi_wpm).contains(&wpm)
    }

    /// The middle speed, for searches that start from a hint.
    #[must_use]
    pub fn center(&self) -> Option<f32> {
        (!self.is_any()).then(|| (self.lo_wpm * self.hi_wpm).sqrt())
    }

    /// Dit length in samples at `rate_hz`, clamped into the range.
    fn clamp_dit(&self, lo: f32, hi: f32, rate_hz: f32) -> (f32, f32) {
        if self.is_any() {
            return (lo, hi);
        }
        let short = 1.2 * rate_hz / self.hi_wpm;
        let long = 1.2 * rate_hz / self.lo_wpm.max(1.0);
        let (a, b) = (lo.max(short), hi.min(long));
        if a <= b {
            (a, b)
        } else {
            (lo, hi)
        }
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct TimedChar {
    pub ch: char,
    /// When the character ended. A word space has the time of the character after it.
    pub time_sec: f32,
}

fn empty() -> DecodedStream {
    DecodedStream {
        text: String::new(),
        wpm: 0.0,
        snr_db: 0.0,
        confidence: 0.0,
        chars: Vec::new(),
    }
}

/// Binarize with a centered window of `window` samples.
pub(crate) fn binarize_window(env: &[f32], window: usize) -> Vec<bool> {
    let n = env.len();
    let window = window.clamp(16, n.max(16));
    if n == 0 {
        return Vec::new();
    }
    let step = (window / 24).max(1);
    let mut knots: Vec<(usize, f32, f32, f32, f32)> = Vec::new();
    let mut idx = 0usize;
    while idx < n {
        let a = idx.saturating_sub(window / 2);
        let b = (idx + window / 2).min(n);
        let levels = percentiles(&env[a..b]);
        knots.push((idx, levels.0, levels.1, levels.2, levels.3));
        idx += step;
    }
    if knots.last().map(|k| k.0) != Some(n - 1) {
        let levels = percentiles(env);
        knots.push((n - 1, levels.0, levels.1, levels.2, levels.3));
    }

    let mut bits = vec![false; n];
    let mut mark = false;
    let mut knot_i = 0usize;
    for i in 0..n {
        while knot_i + 1 < knots.len() && knots[knot_i + 1].0 <= i {
            knot_i += 1;
        }
        let (p10, p25, p75, p98) = if knot_i + 1 < knots.len() {
            let (i0, a0, b0, c0, d0) = knots[knot_i];
            let (i1, a1, b1, c1, d1) = knots[knot_i + 1];
            let denom = (i1 - i0).max(1) as f32;
            let t = (i - i0) as f32 / denom;
            (
                a0 + (a1 - a0) * t,
                b0 + (b1 - b0) * t,
                c0 + (c1 - c0) * t,
                d0 + (d1 - d0) * t,
            )
        } else {
            let k = knots[knot_i];
            (k.1, k.2, k.3, k.4)
        };
        let dense = (p75 - p25).max(0.0);
        let sparse = (p98 - p10).max(0.0);
        // A normal fist fills the window, so the upper quartile sits on the mark.
        // Farnsworth 5 WPM puts one 80 ms dit in that same window. The 75th percentile
        // is then a hair above the noise floor. Treating that hair as the mark set
        // the threshold under the gap between two dits, and "I" was read as "T".
        // The quartile path is only for a window whose upper quartile reached key-down.
        let (on, off) = if p75 >= 0.28 && dense >= p75 * 0.22 {
            (p25 + 0.58 * dense, p25 + 0.34 * dense)
        } else if p98 >= 0.28 && p98 >= p10 * 4.0 && sparse >= 0.20 {
            (p10 + 0.40 * sparse, p10 + 0.12 * sparse)
        } else {
            mark = false;
            bits[i] = false;
            continue;
        };
        mark = if mark { env[i] > off } else { env[i] > on };
        bits[i] = mark;
    }
    bits
}

fn percentiles(values: &[f32]) -> (f32, f32, f32, f32) {
    if values.is_empty() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let mut v = values.to_vec();
    let last = v.len() - 1;
    // Each level blends two neighbouring ranks of the sorted values.
    let spot = |p: f32| -> (usize, usize, f32) {
        let x = p * last as f32;
        let i = x.floor() as usize;
        (i, (i + 1).min(last), x - i as f32)
    };
    let spots = [spot(0.10), spot(0.25), spot(0.75), spot(0.98)];
    let mut ranks = [0usize; 8];
    for (k, &(i, j, _)) in spots.iter().enumerate() {
        ranks[2 * k] = i;
        ranks[2 * k + 1] = j;
    }
    let ranked = order_stats(&mut v, &ranks);
    let at = |k: usize| {
        let t = spots[k].2;
        ranked[2 * k] * (1.0 - t) + ranked[2 * k + 1] * t
    };
    (at(0), at(1), at(2), at(3))
}

/// The values at these ranks (ascending) of `v` once sorted, as a full sort
/// would give them, without sorting: the envelope's levels are taken this
/// way many times a second for every station, and a sort was most of it.
/// `v` is left reordered.
pub(crate) fn order_stats<const N: usize>(v: &mut [f32], ranks: &[usize; N]) -> [f32; N] {
    let mut out = [0.0f32; N];
    // Everything below `lo` is already in place at or under the last rank.
    let mut lo = 0usize;
    let mut last: Option<usize> = None;
    for (slot, &rank) in out.iter_mut().zip(ranks) {
        debug_assert!(last.is_none_or(|l| rank >= l));
        if last != Some(rank) {
            if rank == lo && last.is_some() {
                // The next rank up is the smallest of the rest.
                let (at, _) = v[lo..]
                    .iter()
                    .enumerate()
                    .min_by(|a, b| a.1.total_cmp(b.1))
                    .expect("rank in range");
                v.swap(lo, lo + at);
            } else {
                v[lo..].select_nth_unstable_by(rank - lo, f32::total_cmp);
            }
            lo = rank + 1;
            last = Some(rank);
        }
        *slot = v[rank];
    }
    out
}

fn bits_to_runs(bits: &[bool]) -> Vec<(bool, usize)> {
    let mut runs = Vec::new();
    if bits.is_empty() {
        return runs;
    }
    let mut cur = bits[0];
    let mut len = 1usize;
    for &b in &bits[1..] {
        if b == cur {
            len += 1;
        } else {
            runs.push((cur, len));
            cur = b;
            len = 1;
        }
    }
    runs.push((cur, len));
    runs
}

pub(crate) fn decode_runs(
    runs: &[(bool, usize)],
    rate_hz: f32,
    speed: SpeedRange,
) -> (String, Vec<TimedChar>, f32, f32) {
    let floats: Vec<(bool, f32)> = runs.iter().map(|(m, n)| (*m, *n as f32)).collect();
    let cleaned = cleanup_runs(&floats, rate_hz);
    let Some(timing) = fit_timing(&cleaned, rate_hz, speed) else {
        return (String::new(), Vec::new(), 0.0, 0.0);
    };
    // A fist can land between two dit hypotheses. Try the neighbors and keep
    // the reading with a real call.
    let (text, chars) = classify(&cleaned, &timing, rate_hz);
    let mut best_score = copy_score(&text, timing.confidence);
    let mut best = (text, chars, timing.clone());
    for &scale in &[0.90f32, 1.10] {
        let alt = timing.scaled(scale);
        if !speed.contains(1.2 * rate_hz / alt.dit.max(0.5)) {
            continue;
        }
        let (text, chars) = classify(&cleaned, &alt, rate_hz);
        let score = copy_score(&text, alt.confidence);
        // A longer dit that splits one element into two raises the letter
        // count without improving the reading. Accept a neighbor only
        // when it removes an unknown pattern or it is the first reading with a call.
        let fewer_holes = text.chars().filter(|c| *c == UNKNOWN).count()
            < best.0.chars().filter(|c| *c == UNKNOWN).count();
        let found_call = has_call(&text) && !has_call(&best.0);
        if score > best_score && (fewer_holes || found_call) {
            best_score = score;
            best = (text, chars, alt);
        }
    }
    let (text, chars, timing) = best;
    let wpm = if timing.dit > 0.5 {
        1.2 * rate_hz / timing.dit
    } else {
        0.0
    };
    (text, chars, wpm.clamp(0.0, 80.0), timing.confidence)
}

#[derive(Clone)]
struct Timing {
    dit: f32,
    /// Duration that splits a dit from a dah. Halfway between the two clusters.
    mark_split: f32,
    /// Spaces shorter than this stay inside a character.
    element_max: f32,
    /// Spaces shorter than this end a character. Longer ones also end a word.
    letter_max: f32,
    confidence: f32,
}

impl Timing {
    fn scaled(&self, scale: f32) -> Self {
        Self {
            dit: self.dit * scale,
            mark_split: self.mark_split * scale,
            element_max: self.element_max * scale,
            letter_max: self.letter_max * scale,
            confidence: self.confidence,
        }
    }
}

/// The hard slice again, with elements that a fade or the noise broke into
/// pieces mended once the dit is known. Only tried when the plain reading is
/// shaky, so a clean copy is never second-guessed.
fn mended_rescue(
    runs: &[(bool, usize)],
    bits: &[bool],
    rate_hz: f32,
    speed: SpeedRange,
) -> Option<SoftRead> {
    let floats: Vec<(bool, f32)> = runs.iter().map(|(m, n)| (*m, *n as f32)).collect();
    let cleaned = cleanup_runs(&floats, rate_hz);
    let timing = fit_timing(&cleaned, rate_hz, speed)?;
    let mended = mend_runs(&cleaned, timing.dit * MEND_DITS, timing.dit * 3.8);
    if mended.len() >= cleaned.len() {
        return None;
    }
    let timing = fit_timing(&mended, rate_hz, speed)?;
    let (text, chars) = classify(&mended, &timing, rate_hz);
    let score = copy_score(&text, timing.confidence);
    let wpm = (1.2 * rate_hz / timing.dit.max(0.5)).clamp(0.0, 80.0);
    Some(SoftRead {
        text,
        chars,
        wpm,
        confidence: timing.confidence,
        bits: bits.to_vec(),
        score,
    })
}

/// A keyed level that swings this much across a copy is a fade. A steady
/// carrier measures 1.1 to 1.3 even at 0 dB; the bench's 0.4 Hz, 0.75 deep
/// fade measures about 1.8. A fade can bend a clean-looking copy (NQ7X read
/// as NZ7X), so the rescues get a look.
const FADE_SWING: f32 = 1.5;
/// Points a perfect fit to the keying adds to a reading of a faded signal.
/// Finding a call is worth 90. See `live_monitor_wide` in `bench.rs`.
const FIT_WEIGHT: f32 = 300.0;
/// How far around a sample its mark and space levels are taken from.
const FIT_REACH_SEC: f32 = 0.35;
/// What an average mark a factor of e from its proper length costs the fit.
const UNTIDY_COST: f32 = 1.5;

/// A silence this many dits long inside a short copy is a fade, not a pause.
const HOLE_DITS: f32 = 14.0;

/// Gaps and marks shorter than this many dits are not elements.
const MEND_DITS: f32 = 0.35;

/// Merge marks split by a gap shorter than `min`, and fold marks shorter than
/// `min` into the space around them. A merge that would make a mark longer
/// than `longest` (more than a dah) is two real elements, so it is left alone.
fn mend_runs(runs: &[(bool, f32)], min: f32, longest: f32) -> Vec<(bool, f32)> {
    let mut out: Vec<(bool, f32)> = Vec::new();
    let mut n = 0;
    while n < runs.len() {
        let (mark, dur) = runs[n];
        let inner = n > 0 && n + 1 < runs.len();
        if dur < min && inner {
            if !mark {
                // A short gap between two marks joins them, unless the result
                // would be longer than any element.
                let before = out.last().map_or(0.0, |prev| prev.1);
                let after = runs[n + 1].1;
                if before + dur + after <= longest {
                    if let Some(prev) = out.last_mut() {
                        prev.1 += dur + after;
                    }
                    n += 2;
                    continue;
                }
            } else {
                // A speck of mark between two spaces is noise.
                if let Some(prev) = out.last_mut() {
                    prev.1 += dur;
                }
                n += 1;
                continue;
            }
        }
        match out.last_mut() {
            Some(prev) if prev.0 == mark => prev.1 += dur,
            _ => out.push((mark, dur)),
        }
        n += 1;
    }
    out
}

/// Drop spikes and merge a mark that was split by a tiny gap.
fn cleanup_runs(runs: &[(bool, f32)], rate_hz: f32) -> Vec<(bool, f32)> {
    // Anything under ~8 ms is a click, not an element, even at 50 WPM (dit ~24 ms).
    let spike = (0.008 * rate_hz).max(1.5);
    let mut merged: Vec<(bool, f32)> = Vec::new();
    for &(mark, dur) in runs {
        if dur < spike {
            if let Some(prev) = merged.last_mut() {
                prev.1 += dur;
            }
            continue;
        }
        if let Some(prev) = merged.last_mut() {
            if prev.0 == mark {
                prev.1 += dur;
                continue;
            }
        }
        merged.push((mark, dur));
    }
    merged
}

/// Fit dit length and dah weight without assuming a perfect 3:1 fist.
///
/// A paddle keeps a steady element clock and a wandering letter space. A
/// straight key moves both. The search scores every mark against a dit or a
/// dah and asks the short gaps to agree with the dit, so a heavy fist does
/// not get its dits called dahs.
fn fit_timing(runs: &[(bool, f32)], rate_hz: f32, speed: SpeedRange) -> Option<Timing> {
    let marks: Vec<f32> = runs.iter().filter(|(m, _)| *m).map(|(_, d)| *d).collect();
    let spaces: Vec<f32> = runs.iter().filter(|(m, _)| !*m).map(|(_, d)| *d).collect();
    if marks.len() < 2 {
        return None;
    }
    let (dit_min, dit_max) = speed.clamp_dit((0.010 * rate_hz).max(2.0), 0.16 * rate_hz, rate_hz);
    let mut best_dit = dit_min;
    let mut best_ratio = 3.0f32;
    let mut best_cost = f32::MAX;
    let mut dit = dit_min;
    while dit <= dit_max {
        let mut ratio = 2.05f32;
        while ratio <= 4.3 {
            let cost = timing_cost(&marks, &spaces, dit, ratio);
            if cost < best_cost {
                best_cost = cost;
                best_dit = dit;
                best_ratio = ratio;
            }
            ratio += 0.2;
        }
        dit *= 1.07;
    }
    let mark_split =
        clear_hole(&marks, best_dit, 1.2, 2.6, 1.3).unwrap_or(best_dit * (1.0 + best_ratio) * 0.5);
    // Keep letter gaps out of the element-gap estimate. A straight key's
    // shortest pause between letters can sit near two dits; if that pause is
    // called an element gap, "DE" collapses into one character.
    let mut short_gaps: Vec<f32> = spaces
        .iter()
        .copied()
        .filter(|gap| *gap < best_dit * 1.7 && *gap > 1.0)
        .collect();
    short_gaps.sort_unstable_by(f32::total_cmp);
    let clusters = gap_clusters(&spaces, best_dit);
    let element_max = if let Some(split) = clusters.map(|c| c.element_max) {
        split
    } else if let Some(split) = clear_hole(&spaces, best_dit, 1.2, 2.4, 1.35) {
        split
    } else if short_gaps.len() >= 3 {
        let p90 = short_gaps[(short_gaps.len() * 9) / 10];
        (p90 * 1.12).clamp(best_dit * 1.15, best_dit * 2.05)
    } else {
        best_dit * 1.6
    };
    // Farnsworth practice keeps the dit at 15 WPM and stretches the pauses
    // between letters to a second or more. A fixed multiple of the dit calls
    // every one of those pauses a word space.
    let letter_max = match clusters.and_then(|c| c.letter_max) {
        Some(split) => split,
        None => letter_gap_limit(&spaces, best_dit, element_max),
    };
    let confidence = 1.0 / (1.0 + best_cost / marks.len() as f32);
    Some(Timing {
        dit: best_dit,
        mark_split,
        element_max,
        letter_max,
        confidence,
    })
}

#[derive(Clone, Copy, Debug)]
struct GapSplit {
    /// Between the gaps inside a letter and the gaps between letters.
    element_max: f32,
    /// Between the gaps between letters and word spaces, when the sender's
    /// word spaces are short enough to need it.
    letter_max: Option<f32>,
}

/// Splits taken from the sender's own gaps, for a fist that runs letters
/// and words closer together than the 1, 3 and 7 dits of the standard.
///
/// The gaps under a long pause are sorted into three groups on a log scale,
/// starting from 1, 3 and 7 dits. The split between two groups is the
/// widest hole between them. A split is only used when that hole is clear
/// and each side has a few gaps, so a standard fist is read as before. None
/// when the letter gaps are not compressed.
fn gap_clusters(spaces: &[f32], dit: f32) -> Option<GapSplit> {
    if dit <= 0.0 {
        return None;
    }
    let mut gaps: Vec<f32> = spaces
        .iter()
        .map(|g| g / dit)
        .filter(|g| *g > 0.3 && *g < 10.0)
        .collect();
    if gaps.len() < 8 {
        return None;
    }
    gaps.sort_unstable_by(f32::total_cmp);
    let logs: Vec<f32> = gaps.iter().map(|g| g.ln()).collect();
    let mut centers = [0.0f32, 3.0f32.ln(), 7.0f32.ln()];
    let mut groups = vec![0usize; logs.len()];
    for _ in 0..12 {
        for (g, x) in groups.iter_mut().zip(&logs) {
            *g = (0..3)
                .min_by(|a, b| (x - centers[*a]).abs().total_cmp(&(x - centers[*b]).abs()))
                .unwrap_or(0);
        }
        for (k, center) in centers.iter_mut().enumerate() {
            let members: Vec<f32> = logs
                .iter()
                .zip(&groups)
                .filter(|(_, g)| **g == k)
                .map(|(x, _)| *x)
                .collect();
            if !members.is_empty() {
                *center = members.iter().sum::<f32>() / members.len() as f32;
            }
        }
    }
    let count = |k: usize| groups.iter().filter(|g| **g == k).count();
    // The widest hole between the largest gap of group `k` and the smallest of `k + 1`.
    let split = |k: usize| -> Option<(f32, f32)> {
        let below = gaps
            .iter()
            .zip(&groups)
            .filter(|(_, g)| **g == k)
            .map(|(x, _)| *x)
            .fold(f32::MIN, f32::max);
        let above = gaps
            .iter()
            .zip(&groups)
            .filter(|(_, g)| **g == k + 1)
            .map(|(x, _)| *x)
            .fold(f32::MAX, f32::min);
        (below > 0.0 && above < f32::MAX && above / below >= 1.2).then_some((below, above))
    };
    let letter_center = centers[1].exp();
    // Standard and loose spacing keep the old splits.
    if count(0) < 3 || count(1) < 3 || letter_center > 2.6 {
        return None;
    }
    let (below, above) = split(0)?;
    let element_max = (below * above).sqrt() * dit;
    let letter_max = if count(2) >= 2 && centers[2].exp() < 5.2 {
        split(1).map(|(below, above)| (below * above).sqrt() * dit)
    } else {
        None
    };
    Some(GapSplit {
        element_max,
        letter_max,
    })
}

/// A word space is 7 dits; a loose fist stretches it, but past this a gap is
/// a pause between messages, not the edge of a word.
const WORD_SPACE_MAX_DITS: f32 = 14.0;
/// A pause between repeats of a message, in dits (under a second at 20 WPM).
const PAUSE_MIN_DITS: f32 = 15.0;

/// The pause that still belongs inside a word. Longer than this starts a new word.
fn letter_gap_limit(spaces: &[f32], dit: f32, element_max: f32) -> f32 {
    let fallback = (element_max * 2.6).max(dit * 5.2).min(dit * 8.5);
    let mut gaps: Vec<f32> = spaces
        .iter()
        .copied()
        .filter(|gap| *gap > element_max * 1.2 && *gap < dit * 80.0)
        .collect();
    if gaps.len() < 3 {
        return fallback;
    }
    gaps.sort_unstable_by(f32::total_cmp);
    // The biggest jump between neighbouring gaps splits letters from words.
    // An operator's pause between calls (1-3 s) is a third, longer cluster:
    // the jump up to it is often the biggest, and choosing it glues every
    // word together. So a split whose upper side is still a normal word
    // space wins when there is one; only Farnsworth spacing, where even
    // letter gaps run long, falls through to the jumps above that.
    let biggest_jump = |limit: f32| {
        let mut best_at = 0usize;
        let mut best_ratio = 1.0f32;
        for i in 2..gaps.len() {
            if gaps[i] > limit {
                break;
            }
            let ratio = gaps[i] / gaps[i - 1].max(1.0);
            if ratio > best_ratio {
                best_ratio = ratio;
                best_at = i;
            }
        }
        (best_at, best_ratio)
    };
    let (mut best_at, mut best_ratio) = biggest_jump(f32::INFINITY);
    // Two or more long pauses: a station repeating its call with a breath
    // between. One long gap is usually the end of the message in noise.
    let pauses = gaps
        .iter()
        .filter(|gap| **gap >= dit * PAUSE_MIN_DITS)
        .count();
    if best_at > 0 && gaps[best_at] > dit * WORD_SPACE_MAX_DITS && pauses >= 2 {
        let (at, ratio) = biggest_jump(dit * WORD_SPACE_MAX_DITS);
        // Only a split that looks like letters against words: the upper
        // side at least a short word space, the lower side a letter gap.
        let words = gaps[at..]
            .iter()
            .filter(|gap| **gap <= dit * WORD_SPACE_MAX_DITS)
            .count();
        if ratio >= 1.55
            && at > 0
            && words >= 2
            && gaps[at] >= dit * 5.0
            && gaps[at - 1] <= dit * 4.5
        {
            (best_at, best_ratio) = (at, ratio);
        }
    }
    if best_ratio >= 1.55 && best_at > 0 {
        ((gaps[best_at - 1] + gaps[best_at]) * 0.5).max(dit * 4.0)
    } else {
        // No separate word-space cluster. A straight key's longest pause is
        // the word space, so stretching the limit past it glues the words.
        clear_hole(&gaps, dit, 3.8, 6.3, 1.2).unwrap_or(fallback)
    }
}

/// The middle of the widest hole between two neighbouring gaps, when it lies
/// between `low` and `high` dits, the gap above it is at least `ratio` times
/// the one below, and three gaps are shorter. An uneven hand can stretch one
/// gap in ten well past the others of its kind, and this keeps it with them.
fn clear_hole(gaps: &[f32], dit: f32, low: f32, high: f32, ratio: f32) -> Option<f32> {
    let mut gaps: Vec<f32> = gaps.iter().copied().filter(|g| *g > dit * 0.3).collect();
    gaps.sort_unstable_by(f32::total_cmp);
    let holes = gaps
        .windows(2)
        .skip(2)
        .map(|w| ((w[0] * w[1]).sqrt(), w[1] / w[0]));
    holes
        .filter(|(at, wide)| *at >= dit * low && *at <= dit * high && *wide >= ratio)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(at, _)| at)
}

/// How long a character lasts at a sending speed, first key-down to last key-up.
pub(crate) fn letter_seconds(ch: char, wpm: f32) -> f32 {
    let code = encode_morse(&ch.to_string());
    let marks: usize = code.chars().map(|e| if e == '-' { 3 } else { 1 }).sum();
    let gaps = code.chars().count().saturating_sub(1);
    (marks + gaps) as f32 * 1.2 / wpm.max(1.0)
}

/// Fewer letters than this say too little about the sender's spacing.
const STRETCHED_LETTERS: usize = 12;

/// Join words that a reader broke into single letters.
///
/// Some readers hold a word gap to seven dits. A learner's (Farnsworth)
/// sending stretches the pause between letters past that, so every letter
/// comes back as a word of its own. When nearly all of them do, the
/// sender's own pauses still fall into two groups, and only the longer
/// group ends a word. Copy without two clear groups is left alone.
pub(crate) fn join_stretched_words(d: &mut DecodedStream) {
    if d.wpm < 5.0 {
        return;
    }
    let dit = 1.2 / d.wpm;
    let words = d.text.split_whitespace().count();
    let alone = d
        .text
        .split_whitespace()
        .filter(|word| word.chars().count() == 1)
        .count();
    if words < STRETCHED_LETTERS || alone * 10 < words * 9 {
        return;
    }
    // Each space: where it is, and how long the pause there lasted.
    let pauses: Vec<(usize, f32)> = (1..d.chars.len().saturating_sub(1))
        .filter(|&k| d.chars[k].ch == ' ')
        .map(|k| {
            let (before, after) = (&d.chars[k - 1], &d.chars[k + 1]);
            // Characters are stamped where they end.
            let length = letter_seconds(after.ch, d.wpm);
            (k, after.time_sec - length - before.time_sec)
        })
        .collect();
    let mut sorted: Vec<f32> = pauses.iter().map(|p| p.1.max(dit)).collect();
    sorted.sort_unstable_by(f32::total_cmp);
    // Most pauses end a letter, so the split leaves a good share below it.
    let least = (sorted.len() / 4).max(3);
    let Some((at, ratio)) = (least..sorted.len().saturating_sub(1))
        .map(|i| (i, sorted[i] / sorted[i - 1]))
        .max_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return;
    };
    if ratio < 1.4 {
        return;
    }
    let split = (sorted[at - 1] * sorted[at]).sqrt();
    let joined: Vec<usize> = pauses
        .iter()
        .filter(|(_, pause)| *pause < split)
        .map(|(k, _)| *k)
        .collect();
    let mut k = 0;
    d.chars.retain(|_| {
        k += 1;
        joined.binary_search(&(k - 1)).is_err()
    });
    d.text = d.chars.iter().map(|timed| timed.ch).collect();
}

fn timing_cost(marks: &[f32], spaces: &[f32], dit: f32, ratio: f32) -> f32 {
    let split = dit * (1.0 + ratio) * 0.5;
    let mut cost = 0.0f32;
    for &d in marks {
        let target = if d < split { dit } else { dit * ratio };
        cost += ((d - target).abs() / dit).min(3.0);
    }
    // Short gaps should land near one dit. Huge leading/trailing pauses are capped.
    if !spaces.is_empty() {
        let mut near = 0.0f32;
        let mut n = 0.0f32;
        for &s in spaces {
            if s < dit * 2.4 {
                near += ((s - dit).abs() / dit).min(2.0);
                n += 1.0;
            }
        }
        if n > 0.0 {
            cost += near / n * marks.len() as f32 * 0.35;
        }
    }
    cost
}

fn classify(runs: &[(bool, f32)], timing: &Timing, rate_hz: f32) -> (String, Vec<TimedChar>) {
    let mut text = String::new();
    let mut chars = Vec::new();
    let mut elements = String::new();
    let mut time = 0.0f32;
    let mut pending_space = false;

    let flush_char = |elements: &mut String,
                      text: &mut String,
                      chars: &mut Vec<TimedChar>,
                      time: f32,
                      pending_space: &mut bool| {
        if elements.is_empty() {
            return;
        }
        if *pending_space && !text.is_empty() && !text.ends_with(' ') {
            text.push(' ');
            chars.push(TimedChar {
                ch: ' ',
                time_sec: time / rate_hz,
            });
        }
        *pending_space = false;
        let mut one = [0u8; 4];
        let symbol = match prosign_for(elements) {
            Some(prosign) => prosign,
            None => char_for(elements).unwrap_or(UNKNOWN).encode_utf8(&mut one),
        };
        for ch in symbol.chars() {
            text.push(ch);
            chars.push(TimedChar {
                ch,
                time_sec: time / rate_hz,
            });
        }
        elements.clear();
    };

    for &(mark, dur) in runs {
        if mark {
            if dur < timing.dit * 0.42 || dur > timing.dit * 8.0 {
                time += dur;
                continue;
            }
            if dur < timing.mark_split {
                elements.push('.');
            } else {
                elements.push('-');
            }
        } else if dur < timing.element_max {
            // Still inside the character.
        } else if dur < timing.letter_max {
            flush_char(
                &mut elements,
                &mut text,
                &mut chars,
                time,
                &mut pending_space,
            );
        } else {
            flush_char(
                &mut elements,
                &mut text,
                &mut chars,
                time,
                &mut pending_space,
            );
            pending_space = true;
        }
        time += dur;
    }
    flush_char(
        &mut elements,
        &mut text,
        &mut chars,
        time,
        &mut pending_space,
    );
    // A recording that ends on the last element still needs that character.
    (text, chars)
}

fn snr_from_bits(env: &[f32], bits: &[bool]) -> f32 {
    let mut on = 0.0f64;
    let mut on_n = 0.0f64;
    let mut off = 0.0f64;
    let mut off_n = 0.0f64;
    for (&e, &m) in env.iter().zip(bits) {
        if m {
            on += f64::from(e);
            on_n += 1.0;
        } else {
            off += f64::from(e);
            off_n += 1.0;
        }
    }
    if on_n < 4.0 || off_n < 4.0 {
        return 0.0;
    }
    let on_m = on / on_n;
    let off_m = (off / off_n).max(1e-8);
    let ratio = ((on_m - off_m).max(0.0) / off_m) as f32;
    if ratio <= 1e-4 {
        0.0
    } else {
        (20.0 * ratio.log10()).clamp(0.0, 60.0)
    }
}

/// Levenshtein distance.
#[must_use]
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (cur[j] + 1).min(prev[j + 1] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Character accuracy on letters and digits only, so word spacing does not
/// dominate the score. `1.0` is a perfect decode.
#[must_use]
pub fn char_accuracy(decoded: &str, expected: &str) -> f32 {
    let a = alnum(decoded);
    let b = alnum(expected);
    if b.is_empty() {
        return if a.is_empty() { 1.0 } else { 0.0 };
    }
    let dist = levenshtein(&a, &b);
    (1.0 - dist as f32 / b.len() as f32).max(0.0)
}

fn alnum(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// Entry used by the analyzer. `window_seconds` is the centered threshold window.
#[must_use]
#[cfg(test)]
pub(crate) fn decode_envelope_window(
    env: &[f32],
    rate_hz: f32,
    window_seconds: f32,
) -> DecodedStream {
    decode_envelope_at(env, rate_hz, window_seconds, SpeedRange::ANY)
}

/// [`decode_envelope_window`] with every timing search kept inside `speed`.
#[must_use]
pub fn decode_envelope_at(
    env: &[f32],
    rate_hz: f32,
    window_seconds: f32,
    speed: SpeedRange,
) -> DecodedStream {
    if env.len() < 8 || rate_hz < 1.0 {
        return empty();
    }
    let (start, end) = active_bounds(env, rate_hz);
    if end.saturating_sub(start) < 8 {
        return empty();
    }
    let slice = &env[start..end];
    let window = (window_seconds * rate_hz).round().max(24.0) as usize;
    // A static crash is a few samples tall. A dit, even at 50 WPM, is longer.
    let blanked = blank_crashes(slice);
    // A slow fade makes a short word like "DE" sit under a threshold that was
    // set by a louder character nearby. Level the envelope first.
    let flat = flatten_qsb(&blanked, rate_hz);
    let bits = binarize_window(&flat, window);
    let runs = bits_to_runs(&bits);
    let (mut text, mut chars, mut wpm, mut confidence) = decode_runs(&runs, rate_hz, speed);
    // Audio that starts or stops in the middle of a character leaves a piece
    // of it. That says nothing about how well the rest was read.
    let letter_gap = (3.0 * 1.2 * rate_hz / wpm.max(5.0)) as usize;
    drop_cut_characters(
        &mut text,
        &mut chars,
        start < letter_gap,
        env.len() - end < letter_gap,
    );
    let bits_for_mend = bits.clone();
    let mut snr_bits = bits;
    // Sample-by-sample slicing falls apart near the noise floor. Integrate
    // one dit at a time and keep that reading when it copies a call the hard
    // slice missed.
    let mut hard_score = copy_score(&text, confidence);
    let letters = text.chars().filter(|c| c.is_ascii_alphanumeric()).count();
    let bad = text.chars().filter(|c| *c == UNKNOWN).count();
    // A long, already-clean copy does not need the dit search. That search is
    // for a weak carrier, and it is expensive on a 15 minute practice file.
    let long_clean =
        flat.len() > (rate_hz * 45.0) as usize && letters > 40 && bad * 8 < letters.max(1);
    // A practice tape has no callsign. A confident reading of one is kept as
    // is; re-running the dit search on it would put spaces between letters.
    // Short contest clips still take that search: a fade often needs it.
    let practice =
        flat.len() > (rate_hz * 20.0) as usize && letters >= 4 && bad == 0 && confidence >= 0.75;
    // A fade can swallow a whole word and leave a clean-looking copy around
    // the hole: a silence of many dits between two stretches of keying.
    let dit_samples = 1.2 * rate_hz / wpm.max(5.0);
    let hole = runs.len() > 2
        && runs[1..runs.len() - 1]
            .iter()
            .any(|(mark, n)| !*mark && *n as f32 > HOLE_DITS * dit_samples);
    // Free text (a ragchew) has no call in most windows. A clean, confident
    // slice of it is not shaky just for that.
    let clean_text = confidence >= 0.75 && letters >= 6 && bad == 0;
    let shaky = !long_clean
        && !practice
        && (text.contains(UNKNOWN)
            || confidence < 0.62
            || (!has_call(&text) && !clean_text)
            || hole);
    let faded = !long_clean && !practice && fade_swing(&blanked, rate_hz) > FADE_SWING;
    // The words in a reading say little about a faded one: a wrong letter
    // often spells more. There, how well it fits the keying counts as well.
    let merit = |score: i32, bits: &[bool]| {
        if faded {
            score + (FIT_WEIGHT * keying_fit(&blanked, bits, rate_hz)) as i32
        } else {
            score
        }
    };
    if shaky || faded {
        hard_score = merit(hard_score, &snr_bits);
        // A fade the peak tracker cannot follow leaves the weak half of the
        // copy under the threshold. Level by the loudest nearby element and
        // slice again; keep it only when it reads better.
        let level = level_by_local_peak(&blanked, rate_hz);
        let level_bits = binarize_window(&level, window);
        let level_runs = bits_to_runs(&level_bits);
        let (t2, c2, w2, conf2) = decode_runs(&level_runs, rate_hz, speed);
        let s2 = merit(copy_score(&t2, conf2), &level_bits);
        if s2 > hard_score {
            hard_score = s2;
            text = t2;
            chars = c2;
            wpm = w2;
            confidence = conf2;
            snr_bits = level_bits;
        }
    }
    // On a fade alone, the dit-integrating rescues run on the unleveled
    // envelope and invent letters for a drifting carrier; the segment
    // reader fits its own levels, so only it and the mender are tried.
    let fade_only = faded && !shaky;
    if shaky || faded {
        if let Some(soft) = mended_rescue(&runs, &bits_for_mend, rate_hz, speed) {
            // Mending is a guess; it may only win with a call in hand.
            let score = merit(soft.score, &soft.bits);
            if score > hard_score && has_call(&soft.text) {
                hard_score = score;
                text = soft.text;
                chars = soft.chars;
                wpm = soft.wpm;
                confidence = soft.confidence;
                snr_bits = soft.bits;
            }
        }
        if let Some(soft) =
            soft_rescue(&flat, rate_hz, speed.center().unwrap_or(wpm), speed).filter(|_| !fade_only)
        {
            let score = merit(soft.score, &soft.bits);
            if score > hard_score {
                hard_score = score;
                text = soft.text;
                chars = soft.chars;
                wpm = soft.wpm;
                confidence = soft.confidence;
                snr_bits = soft.bits;
            }
        }
        // The segment reader scores whole elements against a dit length, so
        // it is run at a spread of speeds and the best copy kept.
        {
            // The speed whose element lengths fit the keying best, not the
            // one that happens to spell the most letters.
            let mut speeds: Vec<f32> = SEGMENT_WPM
                .iter()
                .copied()
                .filter(|w| speed.contains(*w))
                .collect();
            if let Some(center) = speed.center() {
                speeds.push(center);
            }
            let mut fitted: Vec<(SoftRead, f32)> = speeds
                .iter()
                .filter_map(|w| segment_read(&blanked, rate_hz, 1.2 / w))
                .collect();
            fitted.sort_by(|a, b| a.1.total_cmp(&b.1));
            let fitted = fitted
                .into_iter()
                .max_by_key(|(soft, _)| merit(soft.score, &soft.bits));
            {
                if let Some((soft, _)) = fitted {
                    let score = merit(soft.score, &soft.bits);
                    if score > hard_score {
                        hard_score = score;
                        text = soft.text;
                        chars = soft.chars;
                        wpm = soft.wpm;
                        confidence = soft.confidence;
                        snr_bits = soft.bits;
                    }
                }
            }
        }
        if let Some(soft) =
            viterbi_rescue(&flat, rate_hz, speed.center().unwrap_or(wpm)).filter(|_| !fade_only)
        {
            if merit(soft.score, &soft.bits) > hard_score {
                text = soft.text;
                chars = soft.chars;
                wpm = soft.wpm;
                confidence = soft.confidence;
                snr_bits = soft.bits;
            }
        }
    }
    // The slicer reads the noise around a weak call as a row of E's and T's.
    if let Some((core_start, core_end)) = keyed_core(slice, rate_hz) {
        (text, chars) = trim_noise_words(chars, core_start, core_end);
    }
    let offset = start as f32 / rate_hz;
    for ch in &mut chars {
        ch.time_sec += offset;
    }
    let wpm = pace_wpm(&snr_bits, rate_hz, wpm).unwrap_or(wpm);
    DecodedStream {
        text,
        wpm,
        snr_db: snr_from_bits(&flat, &snr_bits),
        confidence,
        chars,
    }
}

/// Take out a first or last character that spells nothing, where the audio cut
/// it.
fn drop_cut_characters(
    text: &mut String,
    chars: &mut Vec<TimedChar>,
    cut_first: bool,
    cut_last: bool,
) {
    let known = |c: &TimedChar| c.ch != UNKNOWN && c.ch != ' ';
    if cut_last && chars.last().is_some_and(|c| c.ch == UNKNOWN) && chars.iter().any(known) {
        chars.pop();
        while chars.last().is_some_and(|c| c.ch == ' ') {
            chars.pop();
        }
    }
    if cut_first && chars.first().is_some_and(|c| c.ch == UNKNOWN) {
        let Some(from) = chars.iter().skip(1).position(|c| c.ch != ' ') else {
            return;
        };
        chars.drain(..=from);
    }
    *text = chars.iter().map(|c| c.ch).collect();
}

/// The sending speed measured from the keying the copy was read from.
///
/// A dit and the gap after it inside a character last two dits whatever the
/// mark threshold does to their edges, so a fade that shortens the marks does
/// not read as a faster sender. Averaging the middle half of those periods
/// also gives a finer speed than the readers' whole-frame dit lengths. None
/// when there are too few such pairs or they disagree with the reader's
/// `wpm` by more than 30%.
fn pace_wpm(bits: &[bool], rate_hz: f32, wpm: f32) -> Option<f32> {
    if !(5.0..=80.0).contains(&wpm) {
        return None;
    }
    let dit = 1.2 * rate_hz / wpm;
    let runs = bits_to_runs(bits);
    let mut units: Vec<f32> = runs
        .windows(3)
        .filter(|w| {
            w[0].0
                && !w[1].0
                && w[2].0
                && (w[0].1 as f32) < 2.0 * dit
                && (w[1].1 as f32) < 2.0 * dit
        })
        .map(|w| (w[0].1 + w[1].1) as f32 * 0.5)
        .collect();
    if units.len() < 6 {
        return None;
    }
    units.sort_unstable_by(f32::total_cmp);
    let middle = &units[units.len() / 4..units.len() - units.len() / 4];
    let unit = middle.iter().sum::<f32>() / middle.len() as f32;
    let pace = 1.2 * rate_hz / unit;
    ((pace / wpm - 1.0).abs() <= 0.3).then_some(pace)
}

struct SoftRead {
    text: String,
    chars: Vec<TimedChar>,
    wpm: f32,
    confidence: f32,
    bits: Vec<bool>,
    score: i32,
}

/// Integrate the envelope over a dit, then slice. Four clock phases cover a
/// fist that is not aligned to the first sample.
fn soft_rescue(env: &[f32], rate_hz: f32, hint_wpm: f32, speed: SpeedRange) -> Option<SoftRead> {
    let mut hints = Vec::new();
    if (8.0..62.0).contains(&hint_wpm) {
        hints.push(hint_wpm);
    }
    if hints.is_empty() {
        hints.extend([14.0, 22.0, 32.0]);
    }
    let mut best: Option<SoftRead> = None;
    for hint in hints {
        let dit = 1.2 / hint * rate_hz;
        for &scale in &[0.88f32, 1.0, 1.14] {
            let dit_n = (dit * scale).round().clamp(2.0, rate_hz * 0.2) as usize;
            for phase in 0..4 {
                let start = dit_n * phase / 4;
                if start >= env.len() {
                    continue;
                }
                let bits = integrate_bits(env, start, dit_n);
                let runs = bits_to_runs(&bits);
                let (text, chars, wpm, confidence) = decode_runs(&runs, rate_hz, speed);
                let score = copy_score(&text, confidence);
                let take = best.as_ref().map(|b| score > b.score).unwrap_or(false);
                if best.is_none() || take {
                    best = Some(SoftRead {
                        text,
                        chars,
                        wpm,
                        confidence,
                        bits,
                        score,
                    });
                }
            }
        }
    }
    best
}

fn integrate_bits(env: &[f32], start: usize, dit_n: usize) -> Vec<bool> {
    let mut cells = Vec::new();
    let mut i = start;
    while i < env.len() {
        let end = (i + dit_n).min(env.len());
        if end == i {
            break;
        }
        if end - i < dit_n / 2 && !cells.is_empty() {
            break;
        }
        let sum: f32 = env[i..end].iter().sum();
        cells.push(sum / (end - i) as f32);
        i = end;
    }
    let (lo, hi) = two_means(&cells);
    let mut bits = vec![false; env.len()];
    if hi - lo < 0.12 * hi.max(0.05) {
        return bits;
    }
    let thresh = lo + 0.42 * (hi - lo);
    let mut i = start;
    for &mean in &cells {
        let end = (i + dit_n).min(env.len());
        if mean > thresh {
            for bit in &mut bits[i..end] {
                *bit = true;
            }
        }
        i = end;
    }
    bits
}

fn two_means(values: &[f32]) -> (f32, f32) {
    if values.is_empty() {
        return (0.0, 1.0);
    }
    let mut lo = values.iter().copied().fold(f32::MAX, f32::min);
    let mut hi = values.iter().copied().fold(f32::MIN, f32::max);
    if hi - lo < 1e-6 {
        return (lo, hi);
    }
    for _ in 0..8 {
        let mid = 0.5 * (lo + hi);
        let mut sl = 0.0f32;
        let mut nl = 0.0f32;
        let mut sh = 0.0f32;
        let mut nh = 0.0f32;
        for &x in values {
            if x < mid {
                sl += x;
                nl += 1.0;
            } else {
                sh += x;
                nh += 1.0;
            }
        }
        if nl > 0.0 {
            lo = sl / nl;
        }
        if nh > 0.0 {
            hi = sh / nh;
        }
    }
    (lo, hi)
}

fn has_call(text: &str) -> bool {
    extract_sending_calls(text)
        .iter()
        .any(|call| is_plausible_callsign(call))
}

/// How well `bits` explains the envelope, about 1 at best: the share of the
/// change in level that keying between the nearby mark and space levels
/// accounts for, less how far the marks are from one and three dits.
///
/// Slicing at a threshold always explains the level well, noise included, so
/// neither half is worth much without the other.
fn keying_fit(env: &[f32], bits: &[bool], rate_hz: f32) -> f32 {
    let n = env.len().min(bits.len());
    let mut marks: Vec<f32> = bits_to_runs(&bits[..n])
        .iter()
        .filter(|(mark, _)| *mark)
        .map(|(_, len)| *len as f32)
        .collect();
    if marks.len() < 4 {
        return 0.0;
    }

    // Running totals and counts of the samples keyed one way.
    let totals = |keyed: bool| {
        let mut sums = Vec::with_capacity(n + 1);
        let (mut total, mut count) = (0.0f64, 0.0f64);
        sums.push((total, count));
        for (value, bit) in env.iter().zip(&bits[..n]) {
            if *bit == keyed {
                total += f64::from(*value);
                count += 1.0;
            }
            sums.push((total, count));
        }
        sums
    };
    let (down, up) = (totals(true), totals(false));
    let reach = (FIT_REACH_SEC * rate_hz) as usize;
    let mean = env[..n].iter().map(|v| f64::from(*v)).sum::<f64>() / n as f64;
    let (mut unexplained, mut all) = (0.0, f64::MIN_POSITIVE);
    for i in 0..n {
        let sums = if bits[i] { &down } else { &up };
        // The sample itself is in this stretch, so it is never empty.
        let (from, to) = (sums[i.saturating_sub(reach)], sums[(i + reach + 1).min(n)]);
        let level = (to.0 - from.0) / (to.1 - from.1);
        unexplained += (f64::from(env[i]) - level).powi(2);
        all += (f64::from(env[i]) - mean).powi(2);
    }

    marks.sort_unstable_by(f32::total_cmp);
    let short = marks[marks.len() / 4];
    let off = |dit: f32| {
        let one = |len: &f32| (len / dit).ln().abs().min((len / dit / 3.0).ln().abs());
        marks.iter().map(one).sum::<f32>() / marks.len() as f32
    };
    // From 0.6 to 1.9 of a short mark, 3% apart.
    let untidy = (0..40)
        .map(|step| off(short * 0.6 * 1.03f32.powi(step)))
        .fold(f32::MAX, f32::min);
    (1.0 - unexplained / all) as f32 - UNTIDY_COST * untidy
}

/// Prefer a short exchange that contains a call over a longer string of noise.
fn copy_score(text: &str, confidence: f32) -> i32 {
    let good = text.chars().filter(|c| c.is_ascii_alphanumeric()).count() as i32;
    let bad = text.chars().filter(|c| *c == UNKNOWN).count() as i32;
    if good == 0 {
        return i32::MIN / 4;
    }
    let call = if has_call(text) { 90 } else { 0 };
    let mut words = 0;
    for word in text.split_whitespace() {
        if word == "DE" {
            words += 28;
        } else if word == "CQ" || word == "TEST" {
            words += 10;
        } else if word == "K" || word == "599" {
            words += 6;
        } else if word.chars().all(|c| c.is_ascii_digit()) {
            words += 2;
        }
    }
    let useful = if call > 0 { good } else { good.min(18) };
    (confidence * 24.0) as i32 + useful - bad * 16 + call + words
}

/// Soft dit/dah path. The cost of a sample depends on how far it sits from the
/// keyed level and the noise floor, and a mark has to land near one dit or
/// three. That keeps a weak dit that a hard threshold turns into a space.
fn viterbi_rescue(env: &[f32], rate_hz: f32, hint_wpm: f32) -> Option<SoftRead> {
    let mut hints = Vec::new();
    if (8.0..62.0).contains(&hint_wpm) {
        hints.push(hint_wpm);
    } else {
        hints.extend([16.0, 24.0, 36.0]);
    }
    let mut best: Option<SoftRead> = None;
    for hint in hints {
        let dit_sec = 1.2 / hint;
        for &scale in &[0.92f32, 1.0, 1.08] {
            let Some(read) = viterbi_once(env, rate_hz, dit_sec * scale) else {
                continue;
            };
            let take = best.as_ref().map(|b| read.score > b.score).unwrap_or(true);
            if take {
                best = Some(read);
            }
        }
    }
    best
}

fn viterbi_once(env: &[f32], rate_hz: f32, dit_sec: f32) -> Option<SoftRead> {
    const BINS_PER_DIT: f32 = 6.0;
    const MAX_BINS: usize = 42;
    let bin_n = ((dit_sec * rate_hz) / BINS_PER_DIT)
        .round()
        .clamp(1.0, 80.0) as usize;
    let mut bins = Vec::new();
    let mut i = 0usize;
    while i + bin_n <= env.len() {
        let sum: f32 = env[i..i + bin_n].iter().sum();
        bins.push(sum / bin_n as f32);
        i += bin_n;
    }
    if bins.len() < 12 {
        return None;
    }
    let (off, on) = two_means(&bins);
    if on - off < 0.08 * on.max(0.05) {
        return None;
    }
    let n = bins.len();
    let stride = 2 * MAX_BINS;
    let mut back_kind = vec![0u8; n * stride];
    let mut back_dur = vec![0u8; n * stride];
    let mut prev = vec![f32::MAX; stride];
    let mut cur = vec![f32::MAX; stride];
    let at = |kind: usize, dur: usize| kind * MAX_BINS + dur;
    for kind in 0..2 {
        prev[at(kind, 0)] = emit_cost(bins[0], kind == 1, on, off);
    }
    for (t, &sample) in bins.iter().enumerate().take(n).skip(1) {
        cur.fill(f32::MAX);
        for kind in 0..2 {
            let emission = emit_cost(sample, kind == 1, on, off);
            for d in 1..MAX_BINS {
                let earlier = prev[at(kind, d - 1)];
                if earlier == f32::MAX {
                    continue;
                }
                let next = earlier + emission;
                let slot = at(kind, d);
                if next < cur[slot] {
                    cur[slot] = next;
                    let back = t * stride + slot;
                    back_kind[back] = kind as u8;
                    back_dur[back] = (d - 1) as u8;
                }
            }
            let other = 1 - kind;
            let mut best_c = f32::MAX;
            let mut best_d = 0usize;
            for d in 0..MAX_BINS {
                let earlier = prev[at(other, d)];
                if earlier == f32::MAX {
                    continue;
                }
                let next = earlier + close_penalty((d + 1) as f32, other == 1);
                if next < best_c {
                    best_c = next;
                    best_d = d;
                }
            }
            if best_c < f32::MAX {
                let next = best_c + emission;
                let slot = at(kind, 0);
                if next < cur[slot] {
                    cur[slot] = next;
                    let back = t * stride + slot;
                    back_kind[back] = other as u8;
                    back_dur[back] = best_d as u8;
                }
            }
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let mut best_c = f32::MAX;
    let mut kind = 0usize;
    let mut dur = 0usize;
    for k in 0..2 {
        for d in 0..MAX_BINS {
            if prev[at(k, d)] < best_c {
                best_c = prev[at(k, d)];
                kind = k;
                dur = d;
            }
        }
    }
    if best_c == f32::MAX {
        return None;
    }
    let mut marked = vec![false; n];
    for t in (0..n).rev() {
        marked[t] = kind == 1;
        if t == 0 {
            break;
        }
        let back = t * stride + at(kind, dur);
        let next_kind = back_kind[back] as usize;
        let next_dur = back_dur[back] as usize;
        kind = next_kind;
        dur = next_dur;
    }
    let mut runs: Vec<(bool, f32)> = Vec::new();
    let mut cur_mark = marked[0];
    let mut cur_bins = 1usize;
    for &mark in &marked[1..] {
        if mark == cur_mark {
            cur_bins += 1;
        } else {
            runs.push((cur_mark, (cur_bins * bin_n) as f32));
            cur_mark = mark;
            cur_bins = 1;
        }
    }
    runs.push((cur_mark, (cur_bins * bin_n) as f32));
    let dit = BINS_PER_DIT * bin_n as f32;
    let timing = Timing {
        dit,
        mark_split: dit * 2.0,
        element_max: dit * 2.2,
        letter_max: dit * 5.2,
        confidence: 0.72,
    };
    let (text, chars) = classify(&runs, &timing, rate_hz);
    let mut bits = vec![false; env.len()];
    let mut sample = 0usize;
    for &(mark, dur_samples) in &runs {
        let end = (sample + dur_samples as usize).min(bits.len());
        if mark {
            for bit in &mut bits[sample..end] {
                *bit = true;
            }
        }
        sample = end;
    }
    let score = copy_score(&text, timing.confidence);
    let wpm = (1.2 * rate_hz / dit).clamp(0.0, 80.0);
    Some(SoftRead {
        text,
        chars,
        wpm,
        confidence: timing.confidence,
        bits,
        score,
    })
}

/// Divide the envelope by the loudest element within `LEVEL_REACH_SEC` either
/// side. That follows a fade down into its trough, where `flatten_qsb` holds
/// the old peak. The divisor never drops below a few times the noise floor
/// (or a tenth of the loudest keying), so a word gap is not turned up into
/// marks.
fn level_by_local_peak(env: &[f32], rate_hz: f32) -> Vec<f32> {
    let (peaks, _) = local_peaks(env, rate_hz);
    env.iter().zip(&peaks).map(|(x, p)| x / p).collect()
}

/// How far the keyed level swings across the copy: the ratio of the loudest
/// to the faintest nearby peak, over stretches that are keyed at all.
fn fade_swing(env: &[f32], rate_hz: f32) -> f32 {
    let (peaks, floor) = local_peaks(env, rate_hz);
    let mut keyed: Vec<f32> = peaks.into_iter().filter(|p| *p > floor * 1.5).collect();
    if keyed.len() < 16 {
        return 1.0;
    }
    let ranks = [keyed.len() / 10, keyed.len() * 9 / 10];
    let [lo, hi] = order_stats(&mut keyed, &ranks);
    hi / lo.max(1e-6)
}

fn local_peaks(env: &[f32], rate_hz: f32) -> (Vec<f32>, f32) {
    const LEVEL_REACH_SEC: f32 = 0.4;
    const NOISE_TIMES: f32 = 3.0;
    let n = env.len();
    if n == 0 {
        return (Vec::new(), 0.0);
    }
    let reach = ((LEVEL_REACH_SEC * rate_hz) as usize).max(1);
    // About 12 ms of smoothing, so one noise spike does not set the peak.
    let k = ((0.012 * rate_hz) as usize).max(1);
    let mut smooth = vec![0.0f32; n];
    let mut sum = 0.0f32;
    for i in 0..n {
        sum += env[i];
        if i >= k {
            sum -= env[i - k];
        }
        smooth[i] = sum / (i + 1).min(k) as f32;
    }
    let mut sorted = smooth.clone();
    let [noise, top] = order_stats(&mut sorted, &[n / 5, (n - 1) * 98 / 100]);
    let floor = (noise * NOISE_TIMES).max(top * 0.1).min(top).max(1e-6);
    // Sliding maximum over [i - reach, i + reach] with a monotone queue.
    let mut out = Vec::with_capacity(n);
    let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    let mut next = 0usize;
    for i in 0..n {
        let last = (i + reach).min(n - 1);
        while next <= last {
            while queue.back().is_some_and(|&j| smooth[j] <= smooth[next]) {
                queue.pop_back();
            }
            queue.push_back(next);
            next += 1;
        }
        while queue.front().is_some_and(|&j| j + reach < i) {
            queue.pop_front();
        }
        let peak = queue.front().map_or(floor, |&j| smooth[j].max(floor));
        out.push(peak);
    }
    (out, floor)
}

fn emit_cost(sample: f32, mark: bool, on: f32, off: f32) -> f32 {
    let target = if mark { on } else { off };
    let scale = (on - off).max(0.08);
    let err = (sample - target) / scale;
    err * err * 0.35
}

fn close_penalty(bins: f32, mark: bool) -> f32 {
    let dit = 6.0;
    if mark {
        if bins < 2.0 {
            return 6.0;
        }
        let to_dit = (bins - dit).abs();
        let to_dah = (bins - 3.0 * dit).abs();
        to_dit.min(to_dah) * 0.15
    } else {
        if bins < 2.0 {
            return 3.0;
        }
        let best = [dit, 3.0 * dit, 7.0 * dit]
            .into_iter()
            .map(|target| (bins - target).abs())
            .fold(f32::MAX, f32::min);
        best * 0.07
    }
}

/// Blank isolated envelope spikes. A 1–3 ms crash is shorter than a dit.
fn blank_crashes(env: &[f32]) -> Vec<f32> {
    if env.len() < 16 {
        return env.to_vec();
    }
    let mut sorted = env.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let p95 = sorted[sorted.len() * 95 / 100];
    if p95 < 1e-5 {
        return env.to_vec();
    }
    let gate = p95 * 1.35;
    let mut out = env.to_vec();
    let mut i = 0usize;
    while i < out.len() {
        if out[i] <= gate {
            i += 1;
            continue;
        }
        let start = i;
        while i < out.len() && out[i] > gate {
            i += 1;
        }
        let run = i - start;
        if run > 4 {
            continue;
        }
        let left = if start == 0 {
            0.0
        } else {
            out[start - 1].min(p95)
        };
        let right = if i >= out.len() {
            left
        } else {
            out[i].min(p95)
        };
        for (k, sample) in out[start..i].iter_mut().enumerate() {
            let t = (k + 1) as f32 / (run + 1) as f32;
            *sample = left + (right - left) * t;
        }
    }
    out
}

/// Divide by a slow peak so a fade does not push a whole character under the threshold.
fn flatten_qsb(env: &[f32], rate_hz: f32) -> Vec<f32> {
    // Follow a fade, but never turn the noise floor up into a carrier.
    let attack = 1.0 - (-1.0 / (0.03 * rate_hz.max(1.0))).exp();
    let release = 1.0 - (-1.0 / (1.6 * rate_hz.max(1.0))).exp();
    // A Farnsworth word gap is a few seconds of real silence. Letting the
    // peak tracker follow that silence turns the noise into a string of E's.
    let hold = 1.0 - (-1.0 / (8.0 * rate_hz.max(1.0))).exp();
    let mut peak = 0.0f32;
    let mut out = Vec::with_capacity(env.len());
    for &sample in env {
        if peak < 1e-3 || sample > peak * 0.40 {
            let coeff = if sample > peak { attack } else { release };
            peak += coeff * (sample - peak);
        } else {
            peak += hold * (sample.max(peak * 0.40) - peak);
        }
        let gain = (1.0 / peak.max(1e-4)).min(2.4);
        out.push(sample * gain);
    }
    out
}

/// First and last sample of the keyed carrier, so noise outside the
/// transmission is not read as extra letters.
///
/// Where the carrier is plainly keyed: runs that stay above 40% of the peak
/// for 30 ms. Noise near the floor rarely does that, so it marks where the
/// signal starts and stops better than the looser test that `active_bounds`
/// uses to decide where to look. A narrow look smooths the noise until a
/// lone hump now and then clears that bar too, so the core starts at the
/// first run that has [`CORE_RUNS`] runs within [`CORE_SPAN_SEC`], and ends at
/// the last such run: keying sends one element after another, and noise
/// humps come one at a time. With too few runs for that, every run counts.
fn keyed_core(env: &[f32], rate_hz: f32) -> Option<(f32, f32)> {
    const CORE_RUNS: usize = 3;
    const CORE_SPAN_SEC: f32 = 1.2;
    let mut sorted = env.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let peak = sorted[(sorted.len() - 1) * 99 / 100].max(1e-6);
    let thresh = peak * 0.40;
    let sustain = ((0.03 * rate_hz) as usize).max(2);
    // Each run that held above the threshold long enough: (start, end).
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut run = 0usize;
    for (i, &sample) in env.iter().enumerate() {
        if sample > thresh {
            run += 1;
            if run == sustain {
                runs.push((i + 1 - run, i + 1));
            } else if run > sustain {
                if let Some(last) = runs.last_mut() {
                    last.1 = i + 1;
                }
            }
        } else {
            run = 0;
        }
    }
    let (&(first, _), &(_, last)) = (runs.first()?, runs.last()?);
    let span = (CORE_SPAN_SEC * rate_hz) as usize;
    let clustered = |k: usize| {
        // Some window of CORE_RUNS consecutive runs holding run k spans no more than `span`.
        (k.saturating_sub(CORE_RUNS - 1)..=k).any(|a| {
            let b = a + CORE_RUNS - 1;
            b < runs.len() && runs[b].0.saturating_sub(runs[a].1) <= span
        })
    };
    let start = (0..runs.len()).find(|&k| clustered(k));
    let end = (0..runs.len()).rev().find(|&k| clustered(k));
    let (first, last) = match (start, end) {
        (Some(a), Some(b)) => (runs[a].0, runs[b].1),
        _ => (first, last),
    };
    Some((first as f32 / rate_hz, last as f32 / rate_hz))
}

/// Drop whole words that lie outside the keyed core. A word that touches the
/// core stays, even if some of its elements are weak.
fn trim_noise_words(
    chars: Vec<TimedChar>,
    core_start: f32,
    core_end: f32,
) -> (String, Vec<TimedChar>) {
    const MARGIN_SEC: f32 = 0.05;
    // Split into words with their start and end times.
    let mut words: Vec<Vec<TimedChar>> = Vec::new();
    let mut current: Vec<TimedChar> = Vec::new();
    let mut spaces: Vec<Option<TimedChar>> = Vec::new();
    for ch in chars {
        if ch.ch == ' ' {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
                spaces.push(Some(ch));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        words.push(current);
        spaces.push(None);
    }
    let mut keep = vec![true; words.len()];
    for (k, word) in words.iter().enumerate() {
        let begins = word[0].time_sec;
        // Characters are stamped where they end; allow for a loose stamp.
        let ends = word[word.len() - 1].time_sec + 0.15;
        if begins > core_end + MARGIN_SEC || ends < core_start - MARGIN_SEC {
            keep[k] = false;
        }
    }
    let mut text = String::new();
    let mut out = Vec::new();
    for (k, word) in words.into_iter().enumerate() {
        if !keep[k] {
            continue;
        }
        if !out.is_empty() {
            if let Some(sp) = &spaces[k.saturating_sub(1)] {
                text.push(' ');
                out.push(TimedChar {
                    ch: ' ',
                    time_sec: sp.time_sec,
                });
            }
        }
        for ch in word {
            text.push(ch.ch);
            out.push(ch);
        }
    }
    (text, out)
}

fn active_bounds(env: &[f32], rate_hz: f32) -> (usize, usize) {
    let mut sorted = env.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    // A short call in a long recording never reaches the 90th percentile, so
    // the peak has to come from the upper tail. Key-down sits there; noise does not.
    let peak_at = (sorted.len() - 1) * 99 / 100;
    let peak = sorted[peak_at].max(1e-6);
    let thresh = peak * 0.30;
    let sustain = ((0.012 * rate_hz) as usize).clamp(2, 40);
    let mut first = None;
    let mut last = 0usize;
    let mut run = 0usize;
    for (i, &sample) in env.iter().enumerate() {
        if sample > thresh {
            run += 1;
            if run >= sustain {
                if first.is_none() {
                    first = Some(i + 1 - run);
                }
                last = i;
            }
        } else {
            run = 0;
        }
    }
    let Some(first) = first else {
        return (0, 0);
    };
    let pad = (0.04 * rate_hz) as usize;
    (first.saturating_sub(pad), (last + 1 + pad).min(env.len()))
}

/// Speeds the segment reader tries on a shaky copy.
const SEGMENT_WPM: [f32; 9] = [14.0, 16.0, 18.0, 20.0, 22.0, 25.0, 28.0, 32.0, 36.0];
/// Neighbouring bins share noise through the matched filter, so each bin's
/// evidence is worth about half its face value.
const SEGMENT_EMISSION_WEIGHT: f32 = 0.5;
/// Each mark has to pay its way: noise on its own makes short, lone dits.
const SEGMENT_MARK_COST: f32 = 2.0;
/// Keying this far above the noise is the hard slicer's job. Tried on a clean
/// slow (Farnsworth) tape, the segment reader's faster speeds turn dits into
/// dahs and spell more letters than are there.
const SEGMENT_MAX_DPRIME: f32 = 5.0;

/// Semi-Markov reader for weak keying. The envelope is cut into quarter-dit
/// bins; marks and spaces are whole segments whose lengths are scored
/// against one or three dits (and seven for a word gap), and each bin is
/// scored against a fitted level and spread for key-down and key-up.
/// Returns the read and its cost per bin.
fn segment_read(env: &[f32], rate_hz: f32, dit_sec: f32) -> Option<(SoftRead, f32)> {
    const BPD: usize = 4;
    let bin_n = ((dit_sec * rate_hz) / BPD as f32).round().max(1.0) as usize;
    let bins: Vec<f32> = env
        .chunks_exact(bin_n)
        .map(|c| c.iter().sum::<f32>() / bin_n as f32)
        .collect();
    let n = bins.len();
    if n < 16 {
        return None;
    }
    let (off, on) = fit_levels(&bins)?;
    let dprime = (on.0 - off.0) / (0.5 * (on.1 * on.1 + off.1 * off.1)).sqrt();
    if dprime > SEGMENT_MAX_DPRIME {
        return None;
    }
    let emit = |x: f32, mark: bool| -> f32 {
        let (mu, sd) = if mark { on } else { off };
        let z = (x - mu) / sd;
        SEGMENT_EMISSION_WEIGHT * (0.5 * z * z + sd.ln())
    };
    // Prefix sums of each class's cost, so a segment costs O(1).
    let mut cum = [vec![0.0f32; n + 1], vec![0.0f32; n + 1]];
    for (t, &x) in bins.iter().enumerate() {
        cum[0][t + 1] = cum[0][t] + emit(x, false);
        cum[1][t + 1] = cum[1][t] + emit(x, true);
    }
    let d = BPD as f32;
    let mark_max = 4 * BPD;
    let space_max = 10 * BPD;
    let dur_cost = |len: usize, mark: bool| -> f32 {
        let l = len as f32;
        if mark {
            let dit = ((l - d) / (0.35 * d)).powi(2);
            let dah = ((l - 3.0 * d) / (0.6 * d)).powi(2);
            0.5 * dit.min(dah + 0.4)
        } else {
            let a = ((l - d) / (0.35 * d)).powi(2);
            let b = ((l - 3.0 * d) / (0.7 * d)).powi(2) + 0.4;
            let c = if l >= 6.0 * d {
                1.2
            } else {
                ((l - 7.0 * d) / (1.2 * d)).powi(2) + 1.2
            };
            0.5 * a.min(b).min(c)
        }
    };
    // best[t][k]: cost of the best path whose last segment of kind k ends at t.
    let mut best = vec![[f32::MAX; 2]; n + 1];
    let mut back = vec![[(0usize, 0u8); 2]; n + 1];
    best[0] = [0.0, 0.0];
    for t in 1..=n {
        for kind in 0..2usize {
            let mark = kind == 1;
            let max_len = if mark { mark_max } else { space_max };
            for len in 1..=max_len.min(t) {
                let s = t - len;
                // At the edges a segment may be cut short, so it is not
                // held to an element's length there.
                let shape = if s == 0 || t == n {
                    0.0
                } else {
                    dur_cost(len, mark) + if mark { SEGMENT_MARK_COST } else { 0.0 }
                };
                let seg = cum[kind][t] - cum[kind][s] + shape;
                // A space may follow a space: silence longer than a word gap.
                for prev in 0..2usize {
                    if prev == kind && (mark || s == 0) {
                        continue;
                    }
                    let base = if s == 0 { 0.0 } else { best[s][prev] };
                    if base == f32::MAX {
                        continue;
                    }
                    let extra = if prev == kind { 1.2 } else { 0.0 };
                    let c = base + seg + extra;
                    if c < best[t][kind] {
                        best[t][kind] = c;
                        back[t][kind] = (s, prev as u8);
                    }
                }
            }
        }
    }
    let mut kind = if best[n][1] < best[n][0] { 1usize } else { 0 };
    let fit = best[n][kind] / n as f32;
    let mut t = n;
    let mut segs: Vec<(bool, usize)> = Vec::new();
    while t > 0 {
        let (s, prev) = back[t][kind];
        segs.push((kind == 1, t - s));
        t = s;
        kind = prev as usize;
    }
    segs.reverse();
    let mut runs: Vec<(bool, f32)> = Vec::new();
    for (mark, len) in segs {
        let dur = (len * bin_n) as f32;
        match runs.last_mut() {
            Some(last) if last.0 == mark => last.1 += dur,
            _ => runs.push((mark, dur)),
        }
    }
    let dit = (BPD * bin_n) as f32;
    let timing = Timing {
        dit,
        mark_split: dit * 2.0,
        element_max: dit * 2.2,
        letter_max: dit * 5.2,
        confidence: 0.72,
    };
    let (text, chars) = classify(&runs, &timing, rate_hz);
    let mut bits = vec![false; env.len()];
    let mut at = 0usize;
    for &(mark, dur) in &runs {
        let end = (at + dur as usize).min(bits.len());
        if mark {
            bits[at..end].fill(true);
        }
        at = end;
    }
    let score = copy_score(&text, timing.confidence);
    Some((
        SoftRead {
            text,
            chars,
            wpm: (1.2 * rate_hz / dit).clamp(0.0, 80.0),
            confidence: timing.confidence,
            bits,
            score,
        },
        fit,
    ))
}

/// Fit key-up and key-down as two Gaussians (mean, spread) by EM.
fn fit_levels(bins: &[f32]) -> Option<((f32, f32), (f32, f32))> {
    let mut sorted = bins.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let q = |f: f32| sorted[((sorted.len() - 1) as f32 * f) as usize];
    let mut m0 = q(0.25);
    let mut m1 = q(0.9);
    if m1 - m0 < 1e-6 {
        return None;
    }
    let mut s0 = (m1 - m0) * 0.3;
    let mut s1 = s0;
    let mut w1 = 0.4f32;
    for _ in 0..20 {
        let (mut a0, mut b0, mut c0, mut a1, mut b1, mut c1) =
            (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for &x in bins {
            let p0 = (1.0 - w1) / s0 * (-0.5 * ((x - m0) / s0).powi(2)).exp();
            let p1 = w1 / s1 * (-0.5 * ((x - m1) / s1).powi(2)).exp();
            let r = p1 / (p0 + p1).max(1e-30);
            a1 += r;
            b1 += r * x;
            c1 += r * x * x;
            a0 += 1.0 - r;
            b0 += (1.0 - r) * x;
            c0 += (1.0 - r) * x * x;
        }
        if a0 < 1.0 || a1 < 1.0 {
            return None;
        }
        m0 = b0 / a0;
        m1 = b1 / a1;
        let floor = (m1 - m0).abs() * 0.05 + 1e-6;
        s0 = (c0 / a0 - m0 * m0).max(0.0).sqrt().max(floor);
        s1 = (c1 / a1 - m1 * m1).max(0.0).sqrt().max(floor);
        w1 = (a1 / bins.len() as f32).clamp(0.1, 0.7);
    }
    if m1 <= m0 {
        return None;
    }
    Some(((m0, s0), (m1, s1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stretched_gap_stays_with_its_kind_below_a_clear_hole() {
        // Element gaps of an uneven hand with one of 1.9 dits, then letters.
        let gaps = [0.8, 1.5, 3.0, 1.1, 1.9, 0.9, 3.4, 1.2, 2.9, 1.0];
        let split = clear_hole(&gaps, 1.0, 1.2, 2.4, 1.35).unwrap();
        assert!(split > 1.9 && split < 2.9, "{split}");
        // Lengths that run into each other have no clear place.
        let even: Vec<f32> = (0..12).map(|n| 0.8 * 1.12f32.powi(n)).collect();
        assert_eq!(clear_hole(&even, 1.0, 1.2, 2.4, 1.35), None);
        // Neither has a single short gap before the first long one.
        assert_eq!(clear_hole(&[1.0, 3.0, 3.1], 1.0, 1.2, 2.4, 1.35), None);
    }

    #[test]
    fn the_right_keying_fits_a_fading_signal_best() {
        // Dits and dahs whose level falls to a quarter and comes back.
        let rate = 200.0;
        let keyed: Vec<bool> = [1, 3, 1, 1, 3, 3, 1, 3, 1, 1, 1, 3]
            .iter()
            .flat_map(|dits| [(true, dits * 10), (false, 10)])
            .flat_map(|(mark, len)| std::iter::repeat_n(mark, len))
            .collect();
        let n = keyed.len() as f32;
        let env: Vec<f32> = keyed
            .iter()
            .enumerate()
            .map(|(i, mark)| {
                let fade = 0.625 + 0.375 * (i as f32 / n * std::f32::consts::TAU).cos();
                let noise = 0.03 * ((i * 7919 % 101) as f32 / 101.0);
                noise + if *mark { fade } else { 0.02 }
            })
            .collect();
        let right = keying_fit(&env, &keyed, rate);
        assert!(right > 0.85, "{right}");
        // One threshold for the whole signal loses the marks in the fade.
        let fixed: Vec<bool> = env.iter().map(|level| *level > 0.5).collect();
        let wrong = keying_fit(&env, &fixed, rate);
        assert!(wrong < right - 0.2, "{wrong} {right}");
        // Marks chopped up by noise fit the level but not the timing.
        let chopped: Vec<bool> = (0..keyed.len()).map(|i| keyed[i] && i % 7 != 0).collect();
        assert!(keying_fit(&env, &chopped, rate) < right - 0.1);
        assert_eq!(keying_fit(&env, &vec![false; env.len()], rate), 0.0);
        assert_eq!(keying_fit(&[], &[], rate), 0.0);
    }

    #[test]
    fn perfect_square_envelope_roundtrips() {
        // Build a square envelope for "CQ DE W1AMXY" at 20 WPM, 1000 Hz envelope rate.
        let rate = 1000.0f32;
        let unit = (1.2 / 20.0 * rate).round() as usize; // 60 samples
        let morse = crate::morse::encode_morse("CQ DE W1AMXY");
        let mut env = Vec::new();
        // Leading silence so the first element is not glued to t=0.
        env.extend(std::iter::repeat_n(0.0, unit * 4));
        for token in morse.split(' ') {
            if token == "/" {
                env.extend(std::iter::repeat_n(0.0, unit * 4));
                continue;
            }
            let symbols: Vec<char> = token.chars().collect();
            for (i, sym) in symbols.iter().enumerate() {
                let n = if *sym == '-' { unit * 3 } else { unit };
                env.extend(std::iter::repeat_n(1.0, n));
                if i + 1 != symbols.len() {
                    env.extend(std::iter::repeat_n(0.0, unit));
                }
            }
            env.extend(std::iter::repeat_n(0.0, unit * 3));
        }
        env.extend(std::iter::repeat_n(0.0, unit * 8));
        let decoded = decode_envelope_window(&env, rate, 1.2);
        assert_eq!(decoded.text, "CQ DE W1AMXY", "wpm {}", decoded.wpm);
        assert!((decoded.wpm - 20.0).abs() < 2.0, "wpm {}", decoded.wpm);
    }

    #[test]
    fn farnsworth_letter_gaps_stay_inside_the_word() {
        // 15 WPM characters, with the pauses stretched the way a 5 WPM
        // Farnsworth tape does: about 1.5 s between letters and 3.5 s between words.
        let rate = 1000.0f32;
        let dit = 80usize;
        let mut env = vec![0.0; dit * 4];
        let paint = |env: &mut Vec<f32>, pattern: &str, gap: usize| {
            let symbols: Vec<char> = pattern.chars().collect();
            for (i, sym) in symbols.iter().enumerate() {
                let n = if *sym == '-' { dit * 3 } else { dit };
                env.extend(std::iter::repeat_n(1.0, n));
                if i + 1 != symbols.len() {
                    env.extend(std::iter::repeat_n(0.0, dit));
                }
            }
            env.extend(std::iter::repeat_n(0.0, gap));
        };
        // N O W, then a word gap, then 5.
        paint(&mut env, "-.", dit * 19);
        paint(&mut env, "---", dit * 19);
        paint(&mut env, ".--", dit * 44);
        paint(&mut env, ".....", dit * 8);
        let decoded = decode_envelope_window(&env, rate, 1.2);
        assert_eq!(decoded.text, "NOW 5", "{}", decoded.text);
    }

    /// `text` read with a space after every letter, at 20 WPM characters.
    fn spaced_out(text: &str, letter_dits: f32, word_dits: f32) -> DecodedStream {
        let dit = 0.06f32;
        let mut at = 1.0f32;
        let mut chars = Vec::new();
        for word in text.split(' ') {
            for ch in word.chars() {
                if !chars.is_empty() {
                    chars.push(TimedChar {
                        ch: ' ',
                        time_sec: at,
                    });
                }
                at += letter_seconds(ch, 20.0);
                chars.push(TimedChar { ch, time_sec: at });
                at += letter_dits * dit;
            }
            at += (word_dits - letter_dits) * dit;
        }
        DecodedStream {
            text: chars.iter().map(|timed| timed.ch).collect(),
            wpm: 20.0,
            snr_db: 20.0,
            confidence: 0.9,
            chars,
        }
    }

    #[test]
    fn words_broken_into_letters_by_stretched_pauses_are_joined() {
        // 20 WPM characters at 12 WPM overall: pauses of 8.3 and 19.3 dits.
        let mut read = spaced_out("THE RIVER AND A COIL OF WIRE", 8.3, 19.3);
        assert!(read.text.starts_with("T H E R I"));
        join_stretched_words(&mut read);
        assert_eq!(read.text, "THE RIVER AND A COIL OF WIRE");
        assert_eq!(read.chars.len(), read.text.len());
    }

    #[test]
    fn letters_sent_one_at_a_time_stay_apart() {
        // One even pause throughout: nothing says where a word would end.
        let mut read = spaced_out("KMRSUAPTLOWI", 9.0, 9.0);
        let before = read.text.clone();
        join_stretched_words(&mut read);
        assert_eq!(read.text, before);
        // Too little to judge by.
        let mut read = spaced_out("CQ DE K1ABC", 8.3, 19.3);
        let before = read.text.clone();
        join_stretched_words(&mut read);
        assert_eq!(read.text, before);
    }

    #[test]
    fn farnsworth_single_dit_stays_an_e() {
        // A long threshold window can miss an 80 ms dit, turning "TEXT" into
        // "T XT" and gluing the two dits of "I" into "T".
        let rate = 1000.0f32;
        let dit = 80usize;
        let mut env = vec![0.0; dit * 4];
        let paint = |env: &mut Vec<f32>, pattern: &str, gap: usize| {
            let symbols: Vec<char> = pattern.chars().collect();
            for (i, sym) in symbols.iter().enumerate() {
                let n = if *sym == '-' { dit * 3 } else { dit };
                env.extend(std::iter::repeat_n(1.0, n));
                if i + 1 != symbols.len() {
                    env.extend(std::iter::repeat_n(0.0, dit));
                }
            }
            env.extend(std::iter::repeat_n(0.0, gap));
        };
        let letter = dit * 19;
        paint(&mut env, "-", letter);
        paint(&mut env, ".", letter);
        paint(&mut env, "-..-", letter);
        paint(&mut env, "-", dit * 44);
        paint(&mut env, "..", letter);
        paint(&mut env, "...", dit * 8);
        let decoded = decode_envelope_window(&env, rate, 1.2);
        assert_eq!(decoded.text, "TEXT IS", "{}", decoded.text);
    }

    #[test]
    fn mend_joins_a_split_dah_but_not_two_elements() {
        // A fade nicked a dah: 150 + 10 + 140 ms is one 300 ms element.
        let split = vec![
            (false, 400.0),
            (true, 150.0),
            (false, 10.0),
            (true, 140.0),
            (false, 400.0),
        ];
        let mended = mend_runs(&split, 35.0, 380.0);
        assert_eq!(mended, vec![(false, 400.0), (true, 300.0), (false, 400.0)]);
        // A dah, a short gap, and a dit would be longer than any element.
        let two = vec![
            (false, 400.0),
            (true, 300.0),
            (false, 30.0),
            (true, 100.0),
            (false, 400.0),
        ];
        assert_eq!(mend_runs(&two, 35.0, 380.0), two);
        // A speck of mark in a space is noise.
        let speck = vec![
            (true, 100.0),
            (false, 100.0),
            (true, 8.0),
            (false, 200.0),
            (true, 100.0),
        ];
        assert_eq!(
            mend_runs(&speck, 35.0, 380.0),
            vec![(true, 100.0), (false, 308.0), (true, 100.0)]
        );
    }

    #[test]
    fn leveling_follows_a_fade_but_not_into_the_noise() {
        // Keying at full level, then at a quarter level, then silence.
        let rate = 1000.0f32;
        let mut env = Vec::new();
        for level in [1.0f32, 0.25] {
            for _ in 0..10 {
                env.extend(std::iter::repeat_n(level, 60));
                env.extend(std::iter::repeat_n(0.01, 60));
            }
        }
        env.extend(std::iter::repeat_n(0.01, 1500));
        let level = level_by_local_peak(&env, rate);
        // A faded mark comes back up to near full scale.
        let faded_mark = level[1200 + 600 + 30];
        assert!(faded_mark > 0.9, "{faded_mark}");
        // The noise after the last mark stays well below a mark.
        let tail = level[level.len() - 10];
        assert!(tail < 0.2, "{tail}");
    }

    #[test]
    fn order_stats_match_a_full_sort() {
        let mut seed = 7u64;
        for len in [1usize, 2, 3, 9, 40, 257] {
            let mut v: Vec<f32> = (0..len)
                .map(|_| {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    // Repeats on purpose: ties must come out the same too.
                    ((seed >> 40) % 23) as f32 * 0.5
                })
                .collect();
            let mut sorted = v.clone();
            sorted.sort_by(f32::total_cmp);
            let last = len - 1;
            let ranks = [
                0,
                last / 10,
                last / 10 + 1,
                last / 4,
                last / 2,
                last / 2,
                last * 98 / 100,
                last,
            ];
            let mut ranks = ranks.map(|r| r.min(last));
            ranks.sort_unstable();
            let got = order_stats(&mut v, &ranks);
            assert_eq!(got, ranks.map(|r| sorted[r]), "len {len}");
        }
    }

    #[test]
    fn fade_swing_tells_a_fade_from_a_steady_carrier() {
        let rate = 1000.0f32;
        let keyed = |level: &dyn Fn(usize) -> f32| -> Vec<f32> {
            (0..6000)
                .map(|i| if (i / 60) % 2 == 0 { level(i) } else { 0.02 })
                .collect()
        };
        let steady = keyed(&|_| 1.0);
        assert!(fade_swing(&steady, rate) < 1.2);
        // 0.4 Hz, 0.75 deep, like the bench's qsb row.
        let faded =
            keyed(&|i| 1.0 - 0.375 * (1.0 - (std::f32::consts::TAU * 0.4 * i as f32 / rate).sin()));
        assert!(fade_swing(&faded, rate) > FADE_SWING);
    }

    #[test]
    fn segment_reader_copies_keying_buried_in_noise() {
        // "CQ DE <call>" at 22 WPM, one sample per 5 ms, noise at half the
        // keyed level per sample: the hard slicer breaks it up. Scored over
        // several calls and noise seeds, so it does not hang on one call's
        // letters.
        let rate = 200.0f32;
        let dit = 11usize;
        let read_call = |call: &str, mut seed: u64| -> bool {
            let morse = crate::morse::encode_morse(&format!("CQ DE {call}"));
            let mut key = vec![false; dit * 10];
            for (wi, word) in morse.split(" / ").enumerate() {
                if wi > 0 {
                    key.extend(std::iter::repeat_n(false, dit * 7));
                }
                for (li, letter) in word.split(' ').enumerate() {
                    if li > 0 {
                        key.extend(std::iter::repeat_n(false, dit * 3));
                    }
                    for (ei, e) in letter.chars().enumerate() {
                        if ei > 0 {
                            key.extend(std::iter::repeat_n(false, dit));
                        }
                        let n = if e == '-' { 3 * dit } else { dit };
                        key.extend(std::iter::repeat_n(true, n));
                    }
                }
            }
            key.extend(std::iter::repeat_n(false, dit * 10));
            let mut gauss = || {
                let mut sum = 0.0f32;
                for _ in 0..12 {
                    seed = seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    sum += (seed >> 40) as f32 / (1u64 << 24) as f32;
                }
                sum - 6.0
            };
            let env: Vec<f32> = key
                .iter()
                .map(|&k| if k { 1.0 } else { 0.0 } + 0.5 * gauss())
                .collect();
            segment_read(&env, rate, 1.2 / 22.0).is_some_and(|(read, _)| read.text.contains(call))
        };
        let mut copied = 0;
        let mut runs = 0;
        for call in ["W1AMXY", "K8AXLR", "N7AXZR", "K1ABC"] {
            for seed in [12345, 1, 2, 3, 4, 5] {
                runs += 1;
                copied += usize::from(read_call(call, seed));
            }
        }
        assert!(copied * 4 >= runs * 3, "copied {copied}/{runs}");
    }

    #[test]
    fn noise_words_outside_the_keyed_core_are_dropped() {
        let at = |text: &str, times: &[f32]| -> Vec<TimedChar> {
            text.chars()
                .zip(times)
                .map(|(ch, &time_sec)| TimedChar { ch, time_sec })
                .collect()
        };
        // "E" before, "CQ DE" in the core, then "E E" in the noise after it.
        let chars = at(
            "E CQ DE E E",
            &[0.1, 0.9, 0.9, 1.4, 1.6, 1.8, 2.0, 2.4, 2.4, 3.0, 3.0],
        );
        let (text, kept) = trim_noise_words(chars, 0.85, 2.3);
        assert_eq!(text, "CQ DE");
        assert_eq!(kept.len(), 5);
        // Nothing is dropped when every word touches the core.
        let chars = at("CQ DE", &[0.9, 1.4, 1.6, 1.8, 2.0]);
        assert_eq!(trim_noise_words(chars, 0.9, 2.2).0, "CQ DE");
    }

    #[test]
    fn keyed_core_ignores_short_noise_spikes() {
        let rate = 1000.0f32;
        let mut env = vec![0.05f32; 3000];
        // Two 10 ms spikes of noise, and keying from 1.0 s to 2.0 s.
        env[200..210].fill(1.0);
        env[2600..2610].fill(1.0);
        env[1000..2000].fill(1.0);
        let (start, end) = keyed_core(&env, rate).unwrap();
        assert!((start - 1.0).abs() < 0.01, "{start}");
        assert!((end - 2.0).abs() < 0.01, "{end}");
    }

    #[test]
    fn keyed_core_ignores_lone_noise_humps_after_the_keying() {
        let rate = 1000.0f32;
        let mut env = vec![0.05f32; 6000];
        // Dits and dahs from 0.5 s to 2.0 s.
        let mut t = 500;
        while t < 2000 {
            let len = if (t / 100) % 3 == 0 { 150 } else { 50 };
            env[t..t + len].fill(1.0);
            t += len + 50;
        }
        // Noise humps a narrow look lets through, one every second and a half.
        for at in [3000usize, 4500, 5900] {
            env[at..at + 40].fill(0.6);
        }
        let (start, end) = keyed_core(&env, rate).unwrap();
        assert!((start - 0.5).abs() < 0.01, "{start}");
        assert!((end - 2.0).abs() < 0.06, "{end}");
    }
}
