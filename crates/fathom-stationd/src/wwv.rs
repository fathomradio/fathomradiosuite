// SPDX-License-Identifier: GPL-2.0-or-later

//! UTC from the time code of WWV and WWVH, as a receiver's sound has it.
//!
//! Written from NIST Special Publication 432, "NIST Time and Frequency
//! Services" (2002 edition), chapter 3: a 100 Hz subcarrier carries one
//! pulse a second. A pulse starts 30 ms after the second and ends 200 ms
//! after it for a 0, 500 ms for a 1 and 800 ms for a position marker. Second
//! 0 of a minute has none. Table 3.13 says what each second holds. Both
//! stations send the same code, so this does not tell which one is heard.
//!
//! A minute counts only when the markers and the reserved seconds are in their
//! places, and when another within ten minutes said the time that fits. The
//! code has no other check, and a wrong time would be worse than none.

use std::collections::VecDeque;

/// Steps in a second: one period of the subcarrier each, which leaves out
/// the hum, the ticks and every tone that is a multiple of 100 Hz.
const STEPS: usize = 100;
/// The minute, and a second to slide in.
const KEPT: usize = 61 * STEPS;
/// How far the pulses must stand out before a second is read.
const LEAST_CONTRAST: f32 = 1.4;

/// A minute that was read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Minute {
    /// The time at the start of the minute, in milliseconds since 1970.
    pub utc_ms: i64,
    /// When it started, by the clock the caller gave [`Reader::push`].
    pub started_ms: f64,
}

/// Reads the time code from mono samples.
#[derive(Debug)]
pub struct Reader {
    rate: f64,
    /// Turns of the 100 Hz oscillator, from 0 to 1.
    phase: f64,
    /// Samples taken in all, and at the end of the last step.
    taken: u64,
    sum: (f64, f64),
    /// The last few steps, whose sum is one point of `level`.
    recent: VecDeque<(f64, f64)>,
    level: VecDeque<f32>,
    /// Steps since the start.
    steps: u64,
    /// The caller's clock less the samples' own time. The smallest is the
    /// one least held up on its way.
    zero: VecDeque<(u64, f64)>,
    last: Option<Minute>,
    heard: bool,
}

impl Reader {
    /// For samples at `rate` per second.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self {
            rate: f64::from(rate.max(1_000)),
            phase: 0.0,
            taken: 0,
            sum: (0.0, 0.0),
            recent: VecDeque::new(),
            level: VecDeque::with_capacity(KEPT + 1),
            steps: 0,
            zero: VecDeque::new(),
            last: None,
            heard: false,
        }
    }

    /// The pulses of a time code can be made out now, read or not.
    #[must_use]
    pub fn heard(&self) -> bool {
        self.heard
    }

    /// Start over, as after samples were lost.
    pub fn reset(&mut self) {
        let rate = self.rate;
        *self = Self {
            rate,
            ..Self::new(1_000)
        };
    }

    /// Take samples of which the last arrived at `now_ms`, by a clock that
    /// does not jump. Gives a minute when one was read and fits the last.
    pub fn push(&mut self, samples: &[f32], now_ms: f64) -> Option<Minute> {
        if samples.is_empty() {
            // No sound yet says nothing about how late it comes.
            return None;
        }
        let mut found = None;
        let turn = 100.0 / self.rate;
        for sample in samples {
            let (sin, cos) = (std::f64::consts::TAU * self.phase).sin_cos();
            let sample = if sample.is_finite() {
                f64::from(*sample)
            } else {
                0.0
            };
            self.sum.0 += sample * cos;
            self.sum.1 -= sample * sin;
            self.taken += 1;
            self.phase += turn;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                if self.step() {
                    found = Some(());
                }
            }
        }
        let zero = now_ms - 1_000.0 * self.taken as f64 / self.rate;
        while self.zero.back().is_some_and(|(_, old)| *old >= zero) {
            self.zero.pop_back();
        }
        self.zero.push_back((self.steps, zero));
        while self
            .zero
            .front()
            .is_some_and(|(at, _)| at + (KEPT as u64) < self.steps)
        {
            self.zero.pop_front();
        }
        found?;
        self.minute()
    }

    /// End a step. True once a second, when a minute could have ended.
    fn step(&mut self) -> bool {
        self.recent.push_back(std::mem::take(&mut self.sum));
        if self.recent.len() > 3 {
            self.recent.pop_front();
        }
        let (re, im) = self
            .recent
            .iter()
            .fold((0.0, 0.0), |sum, s| (sum.0 + s.0, sum.1 + s.1));
        if self.level.len() == KEPT {
            self.level.pop_front();
        }
        self.level.push_back(re.hypot(im) as f32);
        self.steps += 1;
        self.level.len() == KEPT && self.steps.is_multiple_of(STEPS as u64)
    }

    fn minute(&mut self) -> Option<Minute> {
        let level = self.level.make_contiguous();
        let Some(edge) = edge(level) else {
            self.heard = false;
            return None;
        };
        self.heard = true;
        // Seconds that start in the first second kept. The edge of a pulse
        // comes 30 ms into its second.
        let first = (edge.round() as usize + STEPS - 3) % STEPS;
        let time = read(level, first)?;
        // `level` is the sum of three steps, so an edge shows a step late.
        let into = edge - 4.0;
        let into = if first as f64 - into > 50.0 {
            into + STEPS as f64
        } else {
            into
        };
        let start = (self.steps - KEPT as u64) as f64 + into;
        let zero = self.zero.front()?.1;
        let new = Minute {
            utc_ms: time,
            started_ms: zero + start * 10.0,
        };
        let last = self.last.replace(new)?;
        let apart = new.started_ms - last.started_ms;
        let said = (new.utc_ms - last.utc_ms) as f64;
        // The same minute may be found twice when the edge wanders.
        ((60_000.0..=600_000.0).contains(&said) && (said - apart).abs() < 100.0).then_some(new)
    }
}

/// Where in a second the pulses start, in steps, when they stand out.
fn edge(level: &[f32]) -> Option<f64> {
    let mut fold = [0.0_f64; STEPS];
    // One deep fade or crash must not outweigh the rest.
    for second in level.as_chunks::<STEPS>().0 {
        let most = second.iter().copied().fold(0.0_f32, f32::max).max(1e-12);
        for (sum, value) in fold.iter_mut().zip(second) {
            *sum += f64::from(value / most);
        }
    }
    // Every pulse is on for 170 ms after the edge, and none is on for the
    // 170 ms before it.
    let mean = |from: usize| (0..17).map(|n| fold[(from + n) % STEPS]).sum::<f64>() / 17.0;
    let rise: Vec<f64> = (0..STEPS)
        .map(|at| mean(at) - mean(at + STEPS - 17))
        .collect();
    let best = (0..STEPS).max_by(|a, b| rise[*a].total_cmp(&rise[*b]))?;
    if mean(best) < f64::from(LEAST_CONTRAST) * mean(best + STEPS - 17) {
        return None;
    }
    let (before, at, after) = (
        rise[(best + STEPS - 1) % STEPS],
        rise[best],
        rise[(best + 1) % STEPS],
    );
    let bend = before - 2.0 * at + after;
    let shift = if bend < 0.0 {
        (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some((best as f64 + shift).rem_euclid(STEPS as f64))
}

/// The time in the 60 seconds from `first`, when they are one whole frame.
fn read(level: &[f32], first: usize) -> Option<i64> {
    let mean = |second: usize, from: usize, to: usize| {
        let at = first + second * STEPS;
        let part = &level[at + from..at + to];
        part.iter().sum::<f32>() / part.len() as f32
    };
    let mut pulses = [(false, false, false); 60];
    for (second, pulse) in pulses.iter_mut().enumerate() {
        // Fading changes the level from second to second, so each is held
        // against its neighbours. Second 0 has no pulse to go by.
        let near = second.saturating_sub(2).max(1)..(second + 3).min(60);
        let count = near.len() as f32;
        let high = near.clone().map(|s| mean(s, 6, 19)).sum::<f32>() / count;
        let low = near.map(|s| mean(s, 84, 99)).sum::<f32>() / count;
        let on = |from, to| mean(second, from, to) > 0.5 * (low + high);
        *pulse = (on(6, 19), on(23, 49), on(53, 79));
    }
    decode(&pulses)
}

/// Seconds that always hold a 0.
const RESERVED: [usize; 14] = [1, 8, 14, 18, 24, 27, 28, 34, 42, 43, 44, 45, 46, 47];
/// How many seconds noise may have made impossible.
const SPOILED: usize = 3;

/// The time that a minute of seconds holds: whether each is on after the
/// pulse of a 0, of a 1 and of a marker began to differ.
fn decode(pulses: &[(bool, bool, bool); 60]) -> Option<i64> {
    // The one second without a pulse says where the minute starts. A frame
    // turned by ten seconds fits in most other ways when few bits are set.
    if pulses[0].0 {
        return None;
    }
    let wrong = pulses
        .iter()
        .enumerate()
        .filter(|(second, (zero, one, marker))| match second {
            0 => *one || *marker,
            s if s % 10 == 9 => !(*zero && *one && *marker),
            s if RESERVED.contains(s) => !zero || *one || *marker,
            _ => !zero || *marker,
        })
        .count();
    if wrong > SPOILED {
        return None;
    }
    let digit = |seconds: &[usize]| {
        let value = seconds
            .iter()
            .enumerate()
            .map(|(n, s)| u32::from(pulses[*s].1) << n)
            .sum::<u32>();
        (value < 10).then_some(i64::from(value))
    };
    let year = 2000 + 10 * digit(&[51, 52, 53, 54])? + digit(&[4, 5, 6, 7])?;
    let minute = 10 * digit(&[15, 16, 17])? + digit(&[10, 11, 12, 13])?;
    let hour = 10 * digit(&[25, 26])? + digit(&[20, 21, 22, 23])?;
    let day = 100 * digit(&[40, 41])? + 10 * digit(&[35, 36, 37, 38])? + digit(&[30, 31, 32, 33])?;
    let leap = i64::from(year % 4 == 0 && (year % 100 != 0 || year % 400 == 0));
    if minute > 59 || hour > 23 || !(1..=365 + leap).contains(&day) {
        return None;
    }
    let past = year - 1;
    let days = 365 * (year - 1970) + (past / 4 - past / 100 + past / 400) - 477 + day - 1;
    Some(((days * 24 + hour) * 60 + minute) * 60_000)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// What each second of a minute holds, by Table 3.13. Longer pulses for
    /// 1 and for markers, in seconds.
    fn frame(year: u32, day: u32, hour: u32, minute: u32) -> [f64; 60] {
        let mut out = [0.2; 60];
        let mut put = |value: u32, seconds: &[usize]| {
            for (n, second) in seconds.iter().enumerate() {
                if value >> n & 1 == 1 {
                    out[*second] = 0.5;
                }
            }
        };
        put(year % 10, &[4, 5, 6, 7]);
        put(year / 10 % 10, &[51, 52, 53, 54]);
        put(minute % 10, &[10, 11, 12, 13]);
        put(minute / 10, &[15, 16, 17]);
        put(hour % 10, &[20, 21, 22, 23]);
        put(hour / 10, &[25, 26]);
        put(day % 10, &[30, 31, 32, 33]);
        put(day / 10 % 10, &[35, 36, 37, 38]);
        put(day / 100, &[40, 41]);
        // UT1 is 0.3 s ahead, and it is summer.
        put(1, &[50]);
        put(3, &[56, 57, 58]);
        put(1, &[2]);
        put(1, &[55]);
        for second in [9, 19, 29, 39, 49, 59] {
            out[second] = 0.8;
        }
        out[0] = 0.0;
        out
    }

    struct Noise(u32);
    impl Noise {
        /// About a normal spread of 1.
        fn next(&mut self) -> f64 {
            let mut one = || {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 17;
                self.0 ^= self.0 << 5;
                f64::from(self.0) / f64::from(u32::MAX)
            };
            (0..12).map(|_| one()).sum::<f64>() - 6.0
        }
    }

    /// `seconds` of sound from `lead` seconds before 23:58 on the last day of
    /// 2027: the code, the ticks, a tone, and noise of `noise` a sample.
    pub(crate) fn sound(rate: u32, lead: f64, seconds: f64, noise: f64, fade: f64) -> Vec<f32> {
        let minutes = [
            frame(27, 365, 23, 57),
            frame(27, 365, 23, 58),
            frame(27, 365, 23, 59),
            frame(28, 1, 0, 0),
            frame(28, 1, 0, 1),
        ];
        let mut random = Noise(7);
        (0..(seconds * f64::from(rate)) as usize)
            .map(|n| {
                let t = n as f64 / f64::from(rate) - lead + 60.0;
                let turn = |hz: f64| (std::f64::consts::TAU * hz * t).sin();
                let (second, into) = (t.floor(), t.fract());
                let long = minutes
                    .get((second / 60.0) as usize)
                    .map_or(0.0, |m| m[second as usize % 60]);
                let code = if (0.03..long.max(0.03)).contains(&into) {
                    turn(100.0)
                } else {
                    0.0
                };
                let tick = if into < 0.005 {
                    4.0 * turn(1000.0)
                } else {
                    0.0
                };
                let strength = 1.0 - fade * (0.5 + 0.5 * (t / 3.7).sin());
                (0.1 * (strength * (code + tick + 2.0 * turn(600.0)) + noise * random.next()))
                    as f32
            })
            .collect()
    }

    /// Everything that is read, with the samples in pieces that arrive late
    /// by up to 40 ms.
    fn run(rate: u32, sound: &[f32]) -> Vec<Minute> {
        let mut reader = Reader::new(rate);
        let mut out = Vec::new();
        let mut taken = 0;
        // Nothing comes while the input opens.
        assert_eq!(reader.push(&[], -2_000.0), None);
        for (n, part) in sound.chunks(rate as usize / 50).enumerate() {
            taken += part.len();
            let now = 1_000.0 * taken as f64 / f64::from(rate) + (n * 17 % 41) as f64;
            out.extend(reader.push(part, now));
        }
        out
    }

    const NOISE: f64 = 2.0;
    const FADE: f64 = 0.6;
    // 2027-12-31 23:58 UTC.
    const AT: i64 = 1_830_297_480_000;

    #[test]
    fn the_time_is_read_over_a_new_year_and_to_the_hundredth() {
        for (rate, lead) in [(48_000, 20.0), (44_100, 33.337), (8_000, 7.905)] {
            let read = run(rate, &sound(rate, lead, 215.0, 0.5, 0.0));
            assert!(read.len() >= 2, "{rate}: {read:?}");
            for minute in read {
                let after = (minute.utc_ms - AT) as f64;
                assert_eq!(after % 60_000.0, 0.0);
                let late = minute.started_ms - (lead * 1_000.0 + after);
                assert!(late.abs() < 15.0, "{rate}: late by {late}");
            }
        }
    }

    #[test]
    fn it_is_read_through_noise_and_fading() {
        let read = run(8_000, &sound(8_000, 12.0, 210.0, NOISE, FADE));
        assert!(!read.is_empty());
        assert!(read
            .iter()
            .all(|m| (m.started_ms - 12_000.0 - (m.utc_ms - AT) as f64).abs() < 40.0));
    }

    #[test]
    fn one_minute_alone_and_other_sounds_give_no_time() {
        // Sixty seconds of the first minute, and not all of the second.
        assert!(run(8_000, &sound(8_000, 2.0, 120.0, 0.2, 0.0)).is_empty());
        let mut random = Noise(3);
        let noise: Vec<f32> = (0..8_000 * 300).map(|_| random.next() as f32).collect();
        assert!(run(8_000, &noise).is_empty());
        let hum: Vec<f32> = (0..8_000 * 150)
            .map(|n| (std::f32::consts::TAU * 100.0 * n as f32 / 8_000.0).sin())
            .collect();
        assert!(run(8_000, &hum).is_empty());
        assert!(run(8_000, &vec![0.0; 8_000 * 70]).is_empty());
    }

    #[test]
    fn a_frame_out_of_place_or_with_an_impossible_time_is_refused() {
        let pulses = |long: [f64; 60]| long.map(|l| (l > 0.1, l > 0.4, l > 0.7));
        let good = pulses(frame(27, 365, 23, 58));
        assert_eq!(decode(&good), Some(AT));
        assert_eq!(decode(&pulses(frame(27, 366, 23, 58))), None);
        assert_eq!(decode(&pulses(frame(28, 366, 24, 0))), None);
        assert!(decode(&pulses(frame(28, 366, 23, 59))).is_some());
        // Turned, also when few bits are set or many.
        for (year, day) in [(0, 1), (26, 359), (27, 365), (28, 10), (77, 277)] {
            for minute in 0..24 * 60 {
                let good = pulses(frame(year, day, minute / 60, minute % 60));
                assert!(decode(&good).is_some());
                for by in 1..60 {
                    let mut turned = good;
                    turned.rotate_left(by);
                    assert_eq!(decode(&turned), None, "{year} {day} {minute} {by}");
                }
            }
        }
    }
}
