//! The time signals of WWV and WWVH.
//!
//! Written from NIST Special Publication 250-67 (2005), chapter 2: the ticks,
//! the minute and hour tones, the standard tones, and the 100 Hz time code.
//!
//! Both stations mark each second with a tick of 5 ms, WWV at 1000 Hz and WWVH
//! at 1200 Hz. A pulse of 100 Hz in each second is a bit of a frame that takes
//! a minute and says the year, the day, the hour and the minute.
//!
//! The receiver first adds up many seconds until the ticks stand out, which
//! says when a second begins. Then it measures the 100 Hz tone in each second,
//! finds the minute by its position markers, and asks which time explains all
//! pulses of the last minutes best. A time is given only when every part of it
//! is much better than the next best.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use fathomdigital_core::{ModeError, SampleRate};

/// Cells of 1 ms are the unit of all times here.
const SECOND: usize = 1_000;
/// The tones that are listened to: the code, and the ticks of both stations.
const TONES: [f64; 3] = [100.0, 1_000.0, 1_200.0];
/// A tick has 5 cycles of 1000 Hz or 6 of 1200 Hz. Over that time the two
/// tones do not disturb each other.
const TICK: usize = 5;
/// Seconds that the average of the ticks reaches back.
const FOLD_S: f64 = 20.0;
/// How far a tick stands out of the rest of the second, in deviations.
const TICKING: f64 = 7.0;
/// A second is measured in these parts, clear of their edges: always high but
/// in the first second of a minute, high for a one, high for a marker, and
/// always low.
const PARTS: [(usize, usize); 4] = [(34, 196), (206, 494), (506, 794), (810, 990)];
/// Minutes of pulses that are looked at together.
const MINUTES: usize = 10;
/// How much better than the next a time has to be, in deviations.
const SURE: f64 = 5.0;
/// Seconds on each side that say how strong the code is, and its phase.
const NEAR: usize = 8;
/// Low against high in the code, for test signals. Annex to figure 2.7.
const LOW: f64 = 1.0 / 3.3;

/// Bits of the frame, lowest first, with their weights: the second they are
/// sent in, by section 2.B.2.f.
const MINUTE: [(usize, u32); 7] = [
    (10, 1),
    (11, 2),
    (12, 4),
    (13, 8),
    (15, 10),
    (16, 20),
    (17, 40),
];
const HOUR: [(usize, u32); 6] = [(20, 1), (21, 2), (22, 4), (23, 8), (25, 10), (26, 20)];
const DAY: [(usize, u32); 10] = [
    (30, 1),
    (31, 2),
    (32, 4),
    (33, 8),
    (35, 10),
    (36, 20),
    (37, 40),
    (38, 80),
    (40, 100),
    (41, 200),
];
const YEAR: [(usize, u32); 8] = [
    (4, 1),
    (5, 2),
    (6, 4),
    (7, 8),
    (51, 10),
    (52, 20),
    (53, 40),
    (54, 80),
];
const UT1: [(usize, u32); 3] = [(56, 1), (57, 2), (58, 4)];
const UT1_PLUS: usize = 50;
const LEAP: usize = 3;
/// Since the start of today, and since the start of the day before.
const SUMMER: [usize; 2] = [55, 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Station {
    /// Fort Collins, Colorado.
    Wwv,
    /// Kauai, Hawaii.
    Wwvh,
}

impl Station {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Wwv => "WWV",
            Self::Wwvh => "WWVH",
        }
    }
}

/// What the frame says besides the time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    /// UT1 less UTC, in tenths of a second.
    pub ut1_tenths: i8,
    /// Daylight saving time in the United States.
    pub summer: bool,
    /// A leap second comes at the end of the month.
    pub leap: bool,
}

/// How far the receiver has come. Each step needs the one before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lock {
    /// The minute is not found yet.
    Seconds,
    /// This second of the minute. Which minute is not known yet.
    Minute { second: u8 },
    /// The second began at this UTC, in milliseconds since 1970. `held` when
    /// it is counted on from pulses that were clearer than those of now.
    Time { utc_ms: i64, held: bool },
}

/// One second that was received.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Second {
    /// The stronger of the two stations.
    pub station: Station,
    /// How far its ticks are above the noise in their bandwidth.
    pub tick_db: f64,
    /// The same for the other station, when its ticks are heard too.
    pub other_db: Option<f64>,
    pub lock: Lock,
    pub notes: Option<Notes>,
    /// Since the second began, by the end of the audio that was given.
    pub ago_s: f64,
}

/// What came of the audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimeEvent {
    Second(Second),
    /// The ticks are gone, or were never there. Once for each time.
    NoTicks,
}

type Cell = [f64; 2];

/// One measured second.
#[derive(Clone, Copy)]
struct Pulse {
    /// Sums over [`PARTS`].
    parts: [Cell; 4],
}

/// Reads the time from audio of an AM receiver.
pub struct TimeReceiver {
    rate: SampleRate,
    phases: [f64; 3],
    /// The cell under way: its sums, and how far through it the audio is.
    sums: [Cell; 3],
    part: f64,
    /// The newest cells of each tone, and how many came before them.
    cells: [VecDeque<Cell>; 3],
    base: u64,
    /// The ticks of both stations, added up over a second: limited, so that
    /// one burst does not weigh more than many ticks.
    folds: [Vec<f64>; 2],
    folded: u64,
    /// How loud the noise around the ticks is, and how loud the ticks.
    noise: [f64; 2],
    ticks: [f64; 2],
    /// The cell in which the next second begins, once that is known.
    next: Option<u64>,
    /// Seconds in which the ticks were somewhere else, or not to be seen.
    lost: u32,
    quiet: bool,
    pulses: VecDeque<Pulse>,
    /// Pulses that came before the kept ones.
    gone: u64,
    /// A second that was counted, and its UTC in seconds.
    known: Option<(u64, i64, Notes)>,
    doubts: u32,
}

impl Default for TimeReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl TimeReceiver {
    #[must_use]
    pub fn new() -> Self {
        Self {
            rate: SampleRate::HZ_12K,
            phases: [0.0; 3],
            sums: [[0.0; 2]; 3],
            part: 0.0,
            cells: Default::default(),
            base: 0,
            folds: [vec![0.0; SECOND], vec![0.0; SECOND]],
            folded: 0,
            noise: [0.0; 2],
            ticks: [0.0; 2],
            next: None,
            lost: 0,
            quiet: false,
            pulses: VecDeque::new(),
            gone: 0,
            known: None,
            doubts: 0,
        }
    }

    /// Start over, after audio went missing or the radio was tuned.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Take audio. The events are for the seconds that ended in it.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        events: &mut Vec<TimeEvent>,
    ) -> Result<(), ModeError> {
        if rate.hz() < 3_000 {
            return Err(ModeError::Message(
                "time signals need at least 3000 samples a second".into(),
            ));
        }
        if rate != self.rate {
            self.reset();
            self.rate = rate;
        }
        let before = events.len();
        let step = SECOND as f64 / f64::from(rate.hz());
        for sample in samples {
            for (tone, phase) in self.phases.iter_mut().enumerate() {
                let (sin, cos) = phase.sin_cos();
                self.sums[tone][0] += f64::from(*sample) * cos;
                self.sums[tone][1] -= f64::from(*sample) * sin;
                *phase = (*phase + TAU * TONES[tone] / f64::from(rate.hz())) % TAU;
            }
            self.part += step;
            if self.part >= 1.0 {
                self.part -= 1.0;
                for (cells, sum) in self.cells.iter_mut().zip(&mut self.sums) {
                    cells.push_back(std::mem::take(sum));
                }
                self.cell(events);
            }
        }
        // They were counted from the cell in which they were ready.
        let end = self.end() as f64 + self.part;
        for event in &mut events[before..] {
            if let TimeEvent::Second(second) = event {
                second.ago_s = (end - second.ago_s) / SECOND as f64;
            }
        }
        Ok(())
    }

    fn end(&self) -> u64 {
        self.base + self.cells[0].len() as u64
    }

    /// A cell is complete.
    fn cell(&mut self, events: &mut Vec<TimeEvent>) {
        let len = self.cells[0].len();
        if len >= TICK {
            let start = self.end() - TICK as u64;
            let at = (start % SECOND as u64) as usize;
            let share = 1.0 / FOLD_S.min((self.folded / SECOND as u64 + 1) as f64);
            for n in 0..2 {
                let sum = add(self.cells[n + 1].range(len - TICK..));
                let level = sum[0].hypot(sum[1]);
                self.noise[n] += (level - self.noise[n]) / 1_000f64.min(self.folded as f64 + 1.0);
                let limited = level.min(6.0 * self.noise[n]);
                self.folds[n][at] += share * (limited - self.folds[n][at]);
            }
            self.folded += 1;
            if self.folded.is_multiple_of(SECOND as u64) && self.folded >= 5 * SECOND as u64 {
                self.look(events);
            }
        }
        while let Some(start) = self.next.filter(|s| s + SECOND as u64 <= self.end()) {
            self.second(start, events);
        }
        // Enough to go back for once the ticks are found.
        while self.cells[0].len() > (FOLD_S as usize + 2) * SECOND {
            self.cells.iter_mut().for_each(|c| {
                c.pop_front();
            });
            self.base += 1;
        }
    }

    /// Where the ticks are in the second, once a second.
    fn look(&mut self, events: &mut Vec<TimeEvent>) {
        let found = [0, 1].map(|n| peak(&self.folds[n]));
        let n = usize::from(found[1].1 > found[0].1);
        let (at, clear) = found[n];
        let Some(next) = self.next else {
            if clear >= TICKING {
                // The first whole second that is still there.
                let back = (self.base + SECOND as u64 - at as u64 % SECOND as u64) % SECOND as u64;
                let first = self.base + (SECOND as u64 - back) % SECOND as u64;
                self.next = Some(first);
                self.lost = 0;
                self.quiet = false;
                self.ticks = [0, 1].map(|n| self.folds[n][at]);
            } else if !self.quiet && self.folded >= 10 * SECOND as u64 {
                self.quiet = true;
                events.push(TimeEvent::NoTicks);
            }
            return;
        };
        let half = SECOND as i64 / 2;
        let off =
            (at as i64 - (next % SECOND as u64) as i64 + half).rem_euclid(SECOND as i64) - half;
        if clear < 0.7 * TICKING || off.abs() > 20 {
            self.lost += 1;
        } else {
            self.lost = 0;
            // The clock of the sound card runs a little fast or slow.
            if clear >= TICKING {
                self.next = Some(next.saturating_add_signed(off.signum()));
            }
        }
        if self.lost > 10 {
            let (rate, cells) = (self.rate, std::mem::take(&mut self.cells));
            let (base, part, phases) = (self.base, self.part, self.phases);
            *self = Self {
                rate,
                cells,
                base,
                part,
                phases,
                quiet: true,
                ..Self::new()
            };
            events.push(TimeEvent::NoTicks);
        }
    }

    /// Measure the second that begins at `start`, and see what it adds.
    fn second(&mut self, start: u64, events: &mut Vec<TimeEvent>) {
        self.next = Some(start + SECOND as u64);
        let Some(from) = start.checked_sub(self.base).map(|n| n as usize) else {
            return;
        };
        // The phase of the tone is counted from the start of the audio, so it
        // is the same in each second.
        for n in 0..2 {
            let level = (from.saturating_sub(2)..from + 3)
                .map(|at| add(self.cells[n + 1].range(at..at + TICK)))
                .map(|sum| sum[0].hypot(sum[1]))
                .fold(0.0, f64::max);
            // None in seconds 29 and 59, so a missing one says little.
            let share = if level > self.ticks[n] { 0.2 } else { 0.05 };
            self.ticks[n] += share * (level - self.ticks[n]);
        }
        let parts = PARTS.map(|(a, b)| add(self.cells[0].range(from + a..from + b)));
        self.pulses.push_back(Pulse { parts });
        if self.pulses.len() > 60 * MINUTES {
            self.pulses.pop_front();
            self.gone += 1;
        }
        let number = self.gone + self.pulses.len() as u64 - 1;
        let mut lock = Lock::Seconds;
        if self.pulses.len() > 2 * NEAR {
            let marks = self.marks();
            if let Some(first) = minute_start(&marks) {
                let second = ((self.pulses.len() - 1 + 60 - first) % 60) as u8;
                lock = Lock::Minute { second };
                if let Some((minute, notes)) = time(&marks, first) {
                    let utc = 60 * minute + i64::from(second);
                    match self.known {
                        Some((n, old, _))
                            if old + (number - n) as i64 != utc && self.doubts < 5 =>
                        {
                            self.doubts += 1;
                        }
                        _ => {
                            self.known = Some((number, utc, notes));
                            self.doubts = 0;
                        }
                    }
                }
            }
        }
        if let Some((n, utc, _)) = self.known {
            lock = Lock::Time {
                utc_ms: 1_000 * (utc + (number - n) as i64),
                held: n != number,
            };
        }
        let db = [0, 1].map(|n| 20.0 * (self.ticks[n] / median(&self.folds[n])).log10());
        let clear = [0, 1].map(|n| peak(&self.folds[n]).1);
        // A strong station leaks a little into the tone of the other.
        let best = usize::from(db[1] > db[0]);
        events.push(TimeEvent::Second(Second {
            station: [Station::Wwv, Station::Wwvh][best],
            tick_db: db[best],
            other_db: (clear[1 - best] >= TICKING && db[1 - best] > db[best] - 6.0)
                .then_some(db[1 - best]),
            lock,
            notes: self.known.map(|(_, _, notes)| notes),
            ago_s: start as f64,
        }));
    }

    /// For each kept pulse, how much speaks for a high tone in its first three
    /// parts, and how uncertain that is.
    fn marks(&self) -> Vec<Mark> {
        let long = PARTS.map(|(a, b)| (b - a) as f64);
        let count = self.pulses.len();
        // The phase and the strength, from the seconds around.
        let near: Vec<Cell> = (0..count)
            .map(|n| {
                let around = n.saturating_sub(NEAR)..(n + NEAR + 1).min(count);
                let size = around.len() as f64 * long[0];
                let sum = self.pulses.range(around).fold([0.0; 2], |s, p| {
                    [s[0] + p.parts[0][0], s[1] + p.parts[0][1]]
                });
                [sum[0] / size, sum[1] / size]
            })
            .collect();
        // What is left of the tone when it is low, and the noise there.
        let (mut low, mut power, mut noise) = (0.0, 0.0, 0.0);
        for (pulse, near) in self.pulses.iter().zip(&near) {
            let last = pulse.parts[3];
            low += (last[0] * near[0] + last[1] * near[1]) / long[3];
            power += near[0].powi(2) + near[1].powi(2);
        }
        let low = (low / power.max(1e-30)).clamp(0.0, 0.7);
        for (pulse, near) in self.pulses.iter().zip(&near) {
            let last = pulse.parts[3];
            let off = [0, 1].map(|n| last[n] - low * near[n] * long[3]);
            noise += (off[0].powi(2) + off[1].powi(2)) / 2.0;
        }
        let noise = noise / count as f64 / long[3];
        let middle = f64::midpoint(1.0, low);
        self.pulses
            .iter()
            .zip(&near)
            .map(|(pulse, near)| {
                let size = near[0].powi(2) + near[1].powi(2);
                let mut mark = Mark::default();
                for (n, long) in long[..3].iter().enumerate() {
                    let part = pulse.parts[n];
                    mark.high[n] = part[0] * near[0] + part[1] * near[1] - middle * size * long;
                    mark.doubt[n] = size * noise * long;
                }
                mark
            })
            .collect()
    }
}

fn add<'a>(cells: impl Iterator<Item = &'a Cell>) -> Cell {
    cells.fold([0.0; 2], |s, c| [s[0] + c[0], s[1] + c[1]])
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    let middle = sorted.len() / 2;
    *sorted.select_nth_unstable_by(middle, f64::total_cmp).1
}

/// The highest place, and how far it is above the others in deviations.
fn peak(fold: &[f64]) -> (usize, f64) {
    let at = (0..fold.len())
        .max_by(|a, b| fold[*a].total_cmp(&fold[*b]))
        .unwrap_or_default();
    let others = || {
        fold.iter()
            .enumerate()
            .filter(|(n, _)| {
                let far = n.abs_diff(at);
                far.min(fold.len() - far) > 30
            })
            .map(|(_, v)| *v)
    };
    let count = others().count() as f64;
    let mean = others().sum::<f64>() / count;
    let spread = (others().map(|v| (v - mean).powi(2)).sum::<f64>() / count).sqrt();
    let clear = (fold[at] - mean) / spread.max(1e-3 * mean).max(1e-30);
    // Strong ticks are limited, so their top is flat. This is its middle.
    let (mut sum, mut size) = (0.0, 0.0);
    for n in -8..=8i64 {
        let over = fold[(at as i64 + n).rem_euclid(fold.len() as i64) as usize] - mean;
        let over = (over - (fold[at] - mean) / 4.0).max(0.0);
        sum += over * n as f64;
        size += over;
    }
    let off = (sum / size.max(1e-30)).round() as i64;
    (
        (at as i64 + off).rem_euclid(fold.len() as i64) as usize,
        clear,
    )
}

/// Evidence of one pulse.
#[derive(Clone, Copy, Default)]
struct Mark {
    /// Above zero when that part is high.
    high: [f64; 3],
    /// Variance of the same.
    doubt: [f64; 3],
}

/// The first pulse that begins a minute, when that is sure.
fn minute_start(marks: &[Mark]) -> Option<usize> {
    let score = |first: usize| -> f64 {
        marks
            .iter()
            .enumerate()
            .map(|(n, mark)| {
                let [a, b, c] = mark.high;
                match (n + 60 - first) % 60 {
                    0 => -a - b - c,
                    second if second % 10 == 9 => a + b + c,
                    // A zero or a one.
                    _ => a + b.abs() - c,
                }
            })
            .sum()
    };
    let scores: Vec<f64> = (0..60).map(score).collect();
    let best = (0..60).max_by(|a, b| scores[*a].total_cmp(&scores[*b]))?;
    // The next best has its markers elsewhere, and at least the same minutes.
    let next = (0..60)
        .filter(|n| *n != best)
        .map(|n| scores[n])
        .fold(f64::MIN, f64::max);
    let holes = (0..marks.len()).filter(|n| n % 60 == best);
    let doubt: f64 = holes.map(|n| marks[n].doubt.iter().sum::<f64>()).sum();
    // No hole yet, no minute.
    (doubt > 0.0 && scores[best] - next > SURE * 2.0 * (2.0 * doubt).sqrt()).then_some(best)
}

/// The value whose bits explain the pulses best, when it is much better than
/// all others. `bit` gives the pulses of a bit, and the value that each of
/// them would have.
fn best(
    values: std::ops::Range<u32>,
    bits: &[(usize, u32)],
    frames: &[(usize, Vec<u32>)],
    marks: &[Mark],
    first: i64,
) -> Option<u32> {
    let pulse = |frame: usize, second: usize| {
        usize::try_from(first + 60 * frame as i64 + second as i64)
            .ok()
            .and_then(|n| marks.get(n))
    };
    let start = values.start;
    let sent: Vec<Vec<bool>> = values
        .clone()
        .map(|value| {
            frames
                .iter()
                .flat_map(|(_, each)| {
                    let value = each[(value - start) as usize];
                    bits.iter().map(move |(_, weight)| has(value, *weight))
                })
                .collect()
        })
        .collect();
    let seen: Vec<(f64, f64)> = frames
        .iter()
        .flat_map(|(frame, _)| {
            bits.iter().map(move |(second, _)| {
                pulse(*frame, *second).map_or((0.0, 0.0), |m| (m.high[1], m.doubt[1]))
            })
        })
        .collect();
    let score = |sent: &[bool]| -> f64 {
        sent.iter()
            .zip(&seen)
            .map(|(one, (high, _))| if *one { *high } else { -high })
            .sum()
    };
    let scores: Vec<f64> = sent.iter().map(|s| score(s)).collect();
    let best = (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b]))?;
    let sure = (0..scores.len()).filter(|n| *n != best).all(|n| {
        let doubt: f64 = sent[n]
            .iter()
            .zip(&sent[best])
            .zip(&seen)
            .filter(|((a, b), _)| a != b)
            .map(|(_, (_, doubt))| doubt)
            .sum();
        doubt > 0.0 && scores[best] - scores[n] > SURE * 2.0 * doubt.sqrt()
    });
    sure.then_some(start + best as u32)
}

/// Whether `value` has the decimal bit of this weight.
fn has(value: u32, weight: u32) -> bool {
    let place = [100, 10, 1].into_iter().find(|p| weight >= *p).unwrap_or(1);
    (value / place % 10) & (weight / place) != 0
}

/// The minute since 1970 that the last pulse is in, and what else is said.
fn time(marks: &[Mark], first: usize) -> Option<(i64, Notes)> {
    // Frame 0 is the one with the oldest pulse.
    let start = if first == 0 { 0 } else { first as i64 - 60 };
    let last = (marks.len() as i64 - 1 - start) / 60;
    let frames = |each: &dyn Fn(i64) -> Option<Vec<u32>>| -> Vec<(usize, Vec<u32>)> {
        (0..=last)
            .filter_map(|n| each(last - n).map(|values| (n as usize, values)))
            .collect()
    };
    let find = |values: std::ops::Range<u32>,
                bits: &[(usize, u32)],
                each: &dyn Fn(i64) -> Option<Vec<u32>>| {
        best(values, bits, &frames(each), marks, start)
    };
    let minute = i64::from(find(0..60, &MINUTE, &|back| {
        Some(
            (0..60)
                .map(|m| (i64::from(m) - back).rem_euclid(60) as u32)
                .collect(),
        )
    })?);
    let hours = |back: i64| -(minute - back).div_euclid(60);
    let hour = i64::from(find(0..24, &HOUR, &|back| {
        Some(
            (0..24)
                .map(|h| (i64::from(h) - hours(back)).rem_euclid(24) as u32)
                .collect(),
        )
    })?);
    // Only frames of the same day, which need no calendar.
    let today = |back: i64| hour - hours(back) >= 0;
    let day = find(1..367, &DAY, &|back| {
        today(back).then(|| (1..367).collect())
    })?;
    let year = find(0..100, &YEAR, &|back| {
        today(back).then(|| (0..100).collect())
    })?;
    let year = 2_000 + i64::from(year);
    if day == 366 && !is_leap(year) {
        return None;
    }
    // The others may take a minute more. Until then they count as not set.
    let bit = |second: usize| -> f64 {
        (0..=last)
            .filter(|n| today(last - n))
            .filter_map(|n| usize::try_from(start + 60 * n + second as i64).ok())
            .filter_map(|n| marks.get(n))
            .map(|m| m.high[1])
            .sum()
    };
    let tenths: u32 = UT1
        .iter()
        .filter(|(second, _)| bit(*second) > 0.0)
        .map(|(_, weight)| weight)
        .sum();
    let notes = Notes {
        ut1_tenths: if bit(UT1_PLUS) > 0.0 {
            tenths as i8
        } else {
            -(tenths as i8)
        },
        summer: bit(SUMMER[0]) > 0.0,
        leap: bit(LEAP) > 0.0,
    };
    let days = days_before(year) + i64::from(day) - 1;
    Some((60 * (24 * days + hour) + minute, notes))
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// Days from 1970 to the start of `year`.
fn days_before(year: i64) -> i64 {
    let y = year - 1;
    365 * (year - 1970) + (y / 4 - y / 100 + y / 400) - (1969 / 4 - 1969 / 100 + 1969 / 400)
}

/// The bits of the minute that begins at `utc_s`: how many milliseconds of
/// each second are high. Only for tests and test signals.
fn frame(utc_s: i64, notes: Notes) -> [usize; 60] {
    let (days, rest) = (utc_s.div_euclid(86_400), utc_s.rem_euclid(86_400) as u32);
    let year = (1970..)
        .take_while(|y| days_before(*y) <= days)
        .last()
        .unwrap_or(1970);
    let day = (days - days_before(year) + 1) as u32;
    let mut high = [200; 60];
    let mut put = |bits: &[(usize, u32)], value: u32| {
        for (second, _) in bits.iter().filter(|(_, weight)| has(value, *weight)) {
            high[*second] = 500;
        }
    };
    put(&MINUTE, rest / 60 % 60);
    put(&HOUR, rest / 3_600);
    put(&DAY, day);
    put(&YEAR, (year % 100) as u32);
    put(&UT1, u32::from(notes.ut1_tenths.unsigned_abs()));
    put(&[(UT1_PLUS, 1)], u32::from(notes.ut1_tenths >= 0));
    put(&[(LEAP, 1)], u32::from(notes.leap));
    put(&SUMMER.map(|s| (s, 1)), u32::from(notes.summer));
    (9..60).step_by(10).for_each(|n| high[n] = 800);
    high[0] = 0;
    high
}

/// Make the audio of `seconds` seconds from `utc_s` on, without the voice.
/// For tests and the test signal: it is a mode that nobody may send.
pub fn simulate(
    station: Station,
    utc_s: i64,
    seconds: usize,
    notes: Notes,
    rate: SampleRate,
    pcm: &mut Vec<f32>,
) {
    let hz = f64::from(rate.hz());
    let tick_hz = match station {
        Station::Wwv => 1_000.0,
        Station::Wwvh => 1_200.0,
    };
    for n in 0..seconds {
        let utc = utc_s + n as i64;
        let second = utc.rem_euclid(60) as usize;
        let high = frame(utc - second as i64, notes)[second];
        let hour = utc.rem_euclid(3_600) == 0;
        let (mark_hz, mark_s) = match second {
            0 => (if hour { 1_500.0 } else { tick_hz }, 0.8),
            29 | 59 => (tick_hz, 0.0),
            _ => (tick_hz, 0.005),
        };
        let tone_hz = if utc.div_euclid(60) % 2 == 0 {
            500.0
        } else {
            600.0
        };
        let from = (n as f64 * hz).round() as usize;
        let to = ((n + 1) as f64 * hz).round() as usize;
        for sample in from..to {
            let t = (sample - from) as f64 / hz;
            let sine = |hz: f64| (TAU * hz * t).sin();
            // Quiet from 10 ms before each tick to 25 ms after it.
            let open = (0.03..0.99).contains(&t) && t >= mark_s;
            let mut level = 0.0;
            if t < mark_s {
                level += sine(mark_hz);
            }
            if open && second < 45 {
                level += 0.5 * sine(tone_hz);
            }
            if (0.03..0.99).contains(&t) && second != 0 {
                let strong = t < high as f64 / 1_000.0;
                level += if strong { 0.5 } else { 0.5 * LOW } * sine(100.0);
            }
            pcm.push((0.45 * level) as f32);
        }
    }
}

#[cfg(test)]
mod tests;
