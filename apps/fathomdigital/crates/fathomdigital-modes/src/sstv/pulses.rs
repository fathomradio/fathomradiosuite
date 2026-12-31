//! Finds a picture whose header was missed, by its regular sync pulses.

use std::collections::VecDeque;

use fathomdigital_dsp::{Complex32, Transform, Transforms};

use super::header::OFF_HZ;
use super::{SstvMode, SYNC_HZ};

/// Time between looks, and the length of one.
const HOP_S: f64 = 0.002;
const LOOK_S: f64 = 0.006;
const POINTS: usize = 256;
/// Looks that are kept, 10 seconds of them.
const KEPT: usize = 5_000;
/// Looks between two searches.
const SEARCH: usize = 250;
/// A picture needs this many lines, and this much time.
const LINES: usize = 7;
const SECONDS: f64 = 4.0;

/// A picture that is under way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Found {
    pub mode: SstvMode,
    /// The sample at which its first known sync pulse starts.
    pub sync: f64,
    pub off_hz: f64,
}

pub(super) struct PulseFinder {
    rate: f64,
    plan: Transform,
    window: Vec<f32>,
    audio: VecDeque<f32>,
    /// Samples taken so far, and those at the next look.
    taken: u64,
    next: f64,
    /// Shares of the power in each bin, and the sample in the middle of the
    /// oldest look.
    looks: VecDeque<Vec<f32>>,
    oldest: f64,
    until: usize,
}

impl PulseFinder {
    pub fn new(rate: f64) -> Self {
        let len = (rate * LOOK_S) as usize;
        let window = (0..len)
            .map(|n| {
                let turn = std::f32::consts::TAU * (n as f32 + 0.5) / len as f32;
                0.5 - 0.5 * turn.cos()
            })
            .collect();
        Self {
            rate,
            plan: Transforms::default().plan(POINTS, false),
            window,
            audio: VecDeque::new(),
            taken: 0,
            next: len as f64,
            looks: VecDeque::new(),
            oldest: 0.0,
            until: SEARCH,
        }
    }

    /// Start over at sample `at`.
    pub fn reset(&mut self, at: u64) {
        self.audio.clear();
        self.looks.clear();
        self.taken = at;
        self.next = at as f64 + self.window.len() as f64;
        self.until = SEARCH;
    }

    pub fn push(&mut self, sample: f32) -> Option<Found> {
        self.audio.push_back(sample);
        self.taken += 1;
        if self.audio.len() > self.window.len() {
            self.audio.pop_front();
        }
        if (self.taken as f64) < self.next {
            return None;
        }
        if self.looks.is_empty() {
            self.oldest = self.next - self.window.len() as f64 / 2.0;
        }
        self.next += HOP_S * self.rate;
        self.look();
        self.until = self.until.saturating_sub(1);
        if self.until > 0 {
            return None;
        }
        self.until = SEARCH;
        self.search()
    }

    fn look(&mut self) {
        let mut points = vec![Complex32::default(); POINTS];
        for ((point, sample), weight) in points.iter_mut().zip(&self.audio).zip(&self.window) {
            point.re = sample * weight;
        }
        self.plan.run(&mut points);
        let top = (3_600.0 / self.step()) as usize;
        let mut shares: Vec<f32> = points[..top].iter().map(|p| p.norm_sqr()).collect();
        let all = shares.iter().sum::<f32>().max(1.0e-12);
        shares.iter_mut().for_each(|share| *share /= all);
        self.looks.push_back(shares);
        if self.looks.len() > KEPT {
            self.looks.pop_front();
            self.oldest += HOP_S * self.rate;
        }
    }

    fn step(&self) -> f64 {
        self.rate / POINTS as f64
    }

    fn search(&self) -> Option<Found> {
        if (self.looks.len() as f64) < SECONDS / HOP_S {
            return None;
        }
        let step = self.step();
        let sync = (SYNC_HZ / step).round() as i64;
        let reach = (OFF_HZ / step) as i64;
        let near = (140.0 / step).round() as usize;
        let mut best: Option<(f32, Found)> = None;
        for bin in sync - reach..=sync + reach {
            let bin = bin as usize;
            let sums = |from: usize, to: usize| -> Vec<f32> {
                let all = self.looks.iter();
                all.map(|look| look[from..to.min(look.len())].iter().sum())
                    .collect()
            };
            let here = sums(bin.saturating_sub(near), bin + near + 1);
            // The pulse is there for a small part of the time.
            let level = here.iter().sum::<f32>() / here.len() as f32;
            if !(0.002..0.25).contains(&level) {
                continue;
            }
            // Nothing of a picture is lower than its sync pulses.
            let below = sums(0, bin.saturating_sub((230.0 / step) as usize));
            for mode in SstvMode::ALL.into_iter().filter(|mode| told(*mode)) {
                let Some((score, first)) = regular(mode, &here, &below) else {
                    continue;
                };
                if best.is_none_or(|(old, _)| score > old) {
                    let (_, sync_ms) = mode.sync();
                    let middle = self.oldest + first as f64 * HOP_S * self.rate;
                    let found = Found {
                        mode,
                        sync: middle - sync_ms / 2_000.0 * self.rate,
                        off_hz: bin as f64 * step - SYNC_HZ,
                    };
                    best = Some((score, found));
                }
            }
        }
        best.map(|(_, found)| found)
    }
}

/// Robot 12 and Robot B&W 12 have the same line and pulse, and these pictures
/// are nearly over when enough of their lines were heard.
fn told(mode: SstvMode) -> bool {
    !matches!(
        mode,
        SstvMode::RobotBw8 | SstvMode::RobotBw12 | SstvMode::Robot12
    )
}

/// How well `here` repeats every line of `mode`, and the look at its first
/// pulse.
fn regular(mode: SstvMode, here: &[f32], below: &[f32]) -> Option<(f32, usize)> {
    let period = mode.line_ms() / 1_000.0 / HOP_S;
    let wanted = LINES.max((SECONDS / HOP_S / period) as usize);
    let have = ((here.len() - 2) as f64 / period) as usize;
    if have < wanted {
        return None;
    }
    // The newest lines, so that an old picture does not weigh down a new one.
    let from = here.len() as f64 - 2.0 - wanted as f64 * period;
    let line = |values: &[f32], place: usize, n: usize| {
        let at = (from + place as f64 + n as f64 * period).round() as usize;
        values[at]
    };
    let folded = |values: &[f32], place: usize| {
        (0..wanted).map(|n| line(values, place, n)).sum::<f32>() / wanted as f32
    };
    let places = period as usize;
    let sums: Vec<f32> = (0..places).map(|place| folded(here, place)).collect();
    let peak = (0..places).max_by(|&a, &b| sums[a].total_cmp(&sums[b]))?;
    let (_, sync_ms) = mode.sync();
    let half = sync_ms / 2_000.0 / HOP_S;
    // The middle of a long pulse, where it is all high.
    let top = sums[peak];
    if top < 0.45 {
        return None;
    }
    let wrap = |place: i64| place.rem_euclid(places as i64) as usize;
    let edge = |way: i64| {
        (1..places as i64 / 2)
            .find(|n| sums[wrap(peak as i64 + way * n)] < 0.5 * top)
            .unwrap_or(places as i64 / 2)
    };
    let (left, right) = (edge(-1), edge(1));
    let long = (left + right - 1) as f64 / 2.0;
    if long > half + 2.0 || long < half - 1.5 {
        return None;
    }
    let middle = peak as i64 + (right - left) / 2;
    // No other pulse in the line, or it would be a mode with shorter ones.
    let away = half as i64 + 3;
    let rest = (away..places as i64 - away).map(|n| sums[wrap(middle + n)]);
    let next = rest.fold(0.0f32, f32::max);
    if next > 0.55 * top {
        return None;
    }
    let lines = (0..wanted).filter(|&n| line(here, wrap(middle), n) > 0.5 * top);
    if lines.count() * 4 < wanted * 3 {
        return None;
    }
    let lowest = (0..places).map(|place| folded(below, place));
    if lowest.fold(0.0f32, f32::max) > 0.35 {
        return None;
    }
    // Back to the first line that was heard at all.
    let mut first = from + wrap(middle) as f64;
    let strong = |at: f64| {
        let at = at.round() as usize;
        here[at.saturating_sub(1)..(at + 2).min(here.len())]
            .iter()
            .any(|v| *v > 0.5 * top)
    };
    while first - period >= 0.0 && strong(first - period) {
        first -= period;
    }
    Some((top - next, first.round() as usize))
}
