//! Finds the header of a picture, wherever it is tuned.

use std::collections::VecDeque;

use fathomdigital_dsp::Spectrum;

use super::{send, tone_power, SstvMode, LEADER_HZ, SYNC_HZ};

/// One look every 10 ms, with a window of one bit.
const LOOK_S: f64 = 0.01;
const BIT_S: f64 = 0.03;
/// Looks to a bit.
const BIT: usize = 3;
/// Looks at the leader: all windows that lie wholly inside its second half.
const LEADER: usize = 28;
/// Bits of a code with its parity: the usual ones, and those of MMSSTV.
const CODES: [usize; 2] = [8, 16];
/// From the first look at the leader to the stop bit of the longest code.
const LOOKS: usize = looks(CODES[1]);
const fn looks(bits: usize) -> usize {
    LEADER + 1 + (bits + 1) * BIT + 2
}
/// How far off a station may be tuned.
pub(super) const OFF_HZ: f64 = 1_000.0;

/// A header that was heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Header {
    pub code: u16,
    /// The sample after its last one.
    pub end: f64,
    /// How much too high every tone is.
    pub off_hz: f64,
}

pub(super) struct HeaderFinder {
    rate: f64,
    spectrum: Spectrum,
    /// The newest samples, and the number of the first.
    audio: VecDeque<f32>,
    first: u64,
    /// Samples until the next look.
    until: usize,
    padded: Vec<f32>,
    power: Vec<f32>,
    /// Shares of the power near each bin, for the last looks.
    looks: VecDeque<Vec<f32>>,
    best: Option<(f32, u32, Header)>,
}

impl HeaderFinder {
    pub fn new(rate: f64) -> Self {
        let len = (rate * 0.08) as usize;
        let len = len.next_power_of_two();
        Self {
            rate,
            spectrum: Spectrum::new(len).expect("a power of two over 16"),
            audio: VecDeque::new(),
            first: 0,
            until: (rate * BIT_S) as usize,
            padded: vec![0.0; len],
            power: vec![0.0; len / 2],
            looks: VecDeque::new(),
            best: None,
        }
    }

    pub fn push(&mut self, sample: f32) -> Option<Header> {
        self.audio.push_back(sample);
        self.until -= 1;
        if self.until > 0 {
            return None;
        }
        self.until = (self.rate * LOOK_S) as usize;
        let keep = (self.rate * (LOOKS as f64 + 6.0) * LOOK_S) as usize;
        while self.audio.len() > keep {
            self.audio.pop_front();
            self.first += 1;
        }
        self.look();
        for (score, off_hz, code) in CODES.map(|bits| self.judge(bits)).into_iter().flatten() {
            if self.best.is_none_or(|(best, ..)| score > best) {
                let end = (self.first + self.audio.len() as u64) as f64;
                let found = Header { code, end, off_hz };
                self.best = Some((score, 0, found));
            }
        }
        let (_, age, found) = self.best.as_mut()?;
        *age += 1;
        if *age < 4 {
            return None;
        }
        let found = *found;
        self.best = None;
        self.looks.clear();
        Some(self.sharpened(found))
    }

    fn look(&mut self) {
        let len = (self.rate * BIT_S) as usize;
        let from = self.audio.len() - len;
        // A window of one bit in the middle of the transform's own, which is
        // so much longer that it changes little.
        self.padded.fill(0.0);
        let at = (self.padded.len() - len) / 2;
        for n in 0..len {
            let turn = std::f32::consts::TAU * (n as f32 + 0.5) / len as f32;
            self.padded[at + n] = self.audio[from + n] * (0.5 - 0.5 * turn.cos());
        }
        if self.spectrum.power(&self.padded, &mut self.power).is_err() {
            return;
        }
        let top = self.bin(3_600.0).min(self.power.len());
        let all: f32 = self.power[..top].iter().sum::<f32>().max(1.0e-12);
        // What lies within half the way to the next tone.
        let near = self.bin(50.0).max(1);
        let shares = (0..top)
            .map(|n| {
                let range = n.saturating_sub(near)..(n + near + 1).min(top);
                self.power[range].iter().sum::<f32>() / all
            })
            .collect();
        self.looks.push_back(shares);
        if self.looks.len() > LOOKS {
            self.looks.pop_front();
        }
    }

    fn bin(&self, hz: f64) -> usize {
        (hz * self.padded.len() as f64 / self.rate).round() as usize
    }

    /// How well the last looks fit a header with a code of `bits`: score, how
    /// far off and code.
    fn judge(&self, bits: usize) -> Option<(f32, f64, u16)> {
        if self.looks.len() < looks(bits) {
            return None;
        }
        let step = self.rate / self.padded.len() as f64;
        let reach = (OFF_HZ / step) as i64;
        let place = |hz: f64, off: i64| (self.bin(hz) as i64 + off) as usize;
        let share = |look: usize, bin: usize| self.looks[look].get(bin).copied().unwrap_or(0.0);
        let stop = self.looks.len() - 1;
        let start = stop - (bits + 1) * BIT;
        let lead = stop + 1 - looks(bits);
        let mut best: Option<(f32, f64, u16)> = None;
        for off in -reach..=reach {
            let sync = place(SYNC_HZ, off);
            let ends = share(start, sync).min(share(stop, sync));
            if ends < 0.25 {
                continue;
            }
            let leader = place(LEADER_HZ, off);
            let steady = (0..LEADER).map(|n| share(lead + n, leader)).sum::<f32>() / LEADER as f32;
            if steady < 0.25 {
                continue;
            }
            // Right up to the start bit, or this is the middle of a long code.
            let last = (LEADER - 4..LEADER).map(|n| share(lead + n, leader));
            if last.sum::<f32>() < 0.2 * 4.0 {
                continue;
            }
            let (one, zero) = (place(1_100.0, off), place(1_300.0, off));
            let mut word = 0u16;
            let mut sure = 0.0;
            let mut clear = true;
            for n in 0..bits {
                let look = start + BIT * (n + 1);
                let (one, zero) = (share(look, one), share(look, zero));
                clear &= one.max(zero) > 0.2 && one.max(zero) > 1.5 * one.min(zero);
                word |= u16::from(one > zero) << n;
                sure += one.max(zero) / bits as f32;
            }
            // Programs send Robot B&W 12 with the wrong parity.
            let (code, even) = if bits == 8 {
                let code = word & 0x7F;
                let even = word.count_ones().is_multiple_of(2);
                (code, even || SstvMode::RobotBw12.code() == Some(code))
            } else {
                // Its parity is in the code already.
                (word, true)
            };
            let known = SstvMode::ALL.iter().any(|mode| mode.code() == Some(code));
            if !clear || !known || !even {
                continue;
            }
            let score = steady + ends + sure;
            if best.is_none_or(|(old, ..)| score > old) {
                best = Some((score, off as f64 * step, code));
            }
        }
        best
    }

    /// The time to a millisecond or so, and the tone to a few hertz.
    fn sharpened(&self, found: Header) -> Header {
        let parts = send::header(found.code);
        let audio: Vec<f32> = self.audio.iter().copied().collect();
        let power = |from: f64, seconds: f64, hz: f64| {
            let start = (from - self.first as f64).round().max(0.0) as usize;
            let end = (start + (seconds * self.rate) as usize).min(audio.len());
            match audio.get(start..end) {
                Some(part) => tone_power(part, self.rate, hz),
                None => 0.0,
            }
        };
        let fit = |end: f64| -> f64 {
            let bits = parts[3..].iter().rev().zip(1..);
            bits.map(|(&(_, hz), n)| {
                power(end - n as f64 * BIT_S * self.rate, BIT_S, hz + found.off_hz)
            })
            .sum()
        };
        let step = self.rate / 2_000.0;
        let ends = (-30..=30).map(|n| found.end + f64::from(n) * step);
        let end = ends
            .map(|end| (fit(end), end))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(found.end, |(_, end)| end);
        let leader = end - ((parts.len() - 3) as f64 * BIT_S + 0.25) * self.rate;
        let off_hz = (-15..=15)
            .map(|n| found.off_hz + f64::from(n))
            .map(|off| (power(leader, 0.2, LEADER_HZ + off), off))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(found.off_hz, |(_, off)| off);
        Header {
            end,
            off_hz,
            ..found
        }
    }
}
