//! Fast packet: bits as the frequency of an FM signal, or as the phase of a
//! carrier in an SSB receiver.
//!
//! Written from two articles by James Miller, G3RUH, "9600 Baud Packet Radio
//! Modem Design" (1988) and "The Shape of Bits to Come" (1991): the scrambler
//! 1 + X^12 + X^17, bits whose spectrum is flat to 5/16 of the bit rate and
//! gone at 11/16, and for BPSK a bit with the shape of a raised cosine over
//! two bit times, as the packet satellites of that time send it.
//!
//! Frames and the change at every 0 are those of [`super::audio`]. Nothing
//! depends on which of the scrambler and that change comes first: one is a sum
//! of three bits and the other of two and a 1, and three 1s are a 1. A receiver
//! therefore reads scrambled and plain signals side by side.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use super::audio::Deframer;

/// Values a bit after the filter.
const PER_BIT: f64 = 8.0;
/// How many bits the receive filter spans.
const SPAN_BITS: f64 = 8.0;
/// Places between two samples that the filter is worked out for.
const PLACES: usize = 32;
/// The scrambler's memory.
const MEMORY: u32 = 17;

/// 1 + X^12 + X^17.
fn mix(bit: bool, sent: u32) -> bool {
    bit ^ (sent >> 11 & 1 == 1) ^ (sent >> 16 & 1 == 1)
}

fn remember(memory: &mut u32, bit: bool) {
    *memory = (*memory << 1 | u32::from(bit)) & ((1 << MEMORY) - 1);
}

pub fn scramble(bits: &mut [bool]) {
    let mut sent = 0;
    for bit in bits {
        *bit = mix(*bit, sent);
        remember(&mut sent, *bit);
    }
}

/// A bit of a baseband signal, `t` bit times from its middle: a spectrum flat
/// to 5/16 of the bit rate and gone at 11/16.
fn nyquist_bit(t: f64) -> f64 {
    const ROLL_OFF: f64 = 3.0 / 8.0;
    let sinc = if t.abs() < 1.0e-9 {
        1.0
    } else {
        (PI * t).sin() / (PI * t)
    };
    let under = 1.0 - (2.0 * ROLL_OFF * t).powi(2);
    if under.abs() < 1.0e-9 {
        return sinc * PI / 4.0;
    }
    sinc * (PI * ROLL_OFF * t).cos() / under
}

/// A bit of a BPSK signal: a raised cosine in time.
fn cosine_bit(t: f64) -> f64 {
    if t.abs() < 1.0 {
        0.5 + 0.5 * (PI * t).cos()
    } else {
        0.0
    }
}

/// The level of each sample, for bits sent as +1 and -1.
pub fn shape(levels: &[bool], baud: f64, hz: f64, narrow: bool) -> impl Iterator<Item = f64> + '_ {
    let reach = if narrow { 8.0 } else { 1.0 };
    let total = (levels.len() as f64 * hz / baud).round() as usize;
    (0..total).map(move |n| {
        // The middle of the first bit is half a bit in.
        let at = n as f64 * baud / hz - 0.5;
        let from = (at - reach).ceil().max(0.0) as usize;
        let to = ((at + reach).floor().max(0.0) as usize).min(levels.len() - 1);
        (from..=to)
            .map(|k| {
                let t = at - k as f64;
                let bit = if narrow {
                    // Faded out where it ends, so nothing is cut off.
                    nyquist_bit(t) * (0.5 + 0.5 * (PI * t / 8.0).cos())
                } else {
                    cosine_bit(t)
                };
                if levels[k] {
                    bit
                } else {
                    -bit
                }
            })
            .sum()
    })
}

/// Where the level between a 1 and a 0 is. A radio off tune moves it.
#[derive(Clone, Copy, Debug)]
enum Middle {
    /// Nowhere else: a carrier has none.
    Zero,
    /// The mean, for scrambled bits, which are as often high as low.
    Mean { now: f64, follow: f64 },
    /// Between the usual high and the usual low one, however often they come.
    /// The flags of a plain signal are low for one bit in eight.
    Between { high: f64, low: f64 },
}

impl Middle {
    fn now(self) -> f64 {
        match self {
            Self::Zero => 0.0,
            Self::Mean { now, .. } => now,
            Self::Between { high, low } => 0.5 * (high + low),
        }
    }

    /// Take a level. From the middle of a bit it comes with how much of it
    /// counts.
    fn push(&mut self, level: f64, whole: Option<f64>) {
        match self {
            Self::Zero => {}
            Self::Mean { now, follow } => *now += *follow * (level - *now),
            Self::Between { high, low } => {
                let Some(part) = whole else {
                    return;
                };
                let (near, far) = if level > 0.5 * (*high + *low) {
                    (high, low)
                } else {
                    (low, high)
                };
                *near += part * (level - *near);
                // Or a level that never comes again would hold it.
                *far += 0.004 * (level - *far);
            }
        }
    }
}

/// Reads the bits of one signal with its own clock and idea of its middle.
#[derive(Clone, Debug)]
struct Eye {
    /// How much of the clock error is put right at a change.
    pull: f64,
    middle: Middle,
    last: f64,
    phase: f64,
    was: bool,
    heard: u32,
    /// The level a bit time ago, and where in a bit it moves most.
    past: [f64; PER_BIT as usize],
    slot: usize,
    moves: (f64, f64),
    plain: Deframer,
    scrambled: Deframer,
    /// Off tune in turns a value, and the carrier's phase in turns.
    turn: f64,
    carrier: f64,
    middle_turn: f64,
}

impl Eye {
    fn new(pull: f64, middle: Middle, turn: f64) -> Self {
        Self {
            pull,
            middle,
            last: 0.0,
            phase: 0.0,
            was: false,
            heard: 0,
            past: [0.0; PER_BIT as usize],
            slot: 0,
            moves: (0.0, 0.0),
            plain: Deframer::default(),
            scrambled: Deframer::default(),
            turn,
            carrier: 0.0,
            middle_turn: turn,
        }
    }

    fn push(&mut self, value: (f64, f64), carrier: bool, found: &mut dyn FnMut(Vec<u8>)) {
        let step = 1.0 / PER_BIT;
        let (mut level, mut across) = value;
        if carrier {
            let (sin, cos) = (TAU * self.carrier).sin_cos();
            (level, across) = (level * cos + across * sin, across * cos - level * sin);
            self.carrier = (self.carrier + self.turn).fract();
        } else {
            self.middle.push(level, None);
            level -= self.middle.now();
        }
        let plain = matches!(self.middle, Middle::Between { .. });
        let searching = plain && self.plain.is_early();
        if plain {
            self.search(level + self.middle.now());
        }
        let last = std::mem::replace(&mut self.last, level);
        let before = self.phase;
        self.phase += step;
        if before < 0.5 && self.phase >= 0.5 {
            let part = (0.5 - before) / step;
            let there = last + (level - last) * part;
            let high = there > 0.0;
            let middle = self.middle.now();
            // Quick on flags, steady in a frame.
            let part = if searching { 0.3 } else { 0.08 };
            self.middle.push(there + middle, Some(part));
            let bit = high == self.was;
            self.was = high;
            if let Some(frame) = self.plain.push(bit) {
                found(frame);
            }
            let clear = mix(bit, self.heard);
            remember(&mut self.heard, bit);
            if let Some(frame) = self.scrambled.push(clear) {
                found(frame);
            }
            if carrier {
                self.steer(level, across);
            }
        }
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            if searching {
                // Here it cannot pass the reading point, and lose a bit.
                self.phase -= 0.5 * self.ahead();
            }
        }
        if !searching && (last > 0.0) != (level > 0.0) {
            let since = level / (level - last) * step;
            let crossed = (self.phase - since).rem_euclid(1.0);
            let error = crossed - crossed.round();
            // Never pull back over the reading point, or a bit counts twice.
            let next = self.phase - self.pull * error;
            if (self.phase < 0.5) == (next < 0.5) {
                self.phase = next.rem_euclid(1.0);
            }
        }
    }

    /// Find the clock of a plain signal between its frames. Flags have two
    /// changes in eight bits, one on each side of a single bit, and following
    /// those can settle half a bit off. How much the level moves in one bit
    /// time is greatest at the middles of the bits, wherever the middle of
    /// the signal is.
    fn search(&mut self, level: f64) {
        let moved = level - std::mem::replace(&mut self.past[self.slot], level);
        let place = self.slot as f64 / PER_BIT;
        let (sin, cos) = (TAU * place).sin_cos();
        let keep = 1.0 - 1.0 / (16.0 * PER_BIT);
        self.moves.0 = keep * self.moves.0 + moved * moved * cos;
        self.moves.1 = keep * self.moves.1 + moved * moved * sin;
        self.slot = (self.slot + 1) % self.past.len();
    }

    /// How far the clock is ahead of what [`Self::search`] found, right after
    /// it has begun a new bit.
    fn ahead(&self) -> f64 {
        let place = (self.slot as f64 - 1.0) / PER_BIT;
        let middles = self.moves.1.atan2(self.moves.0) / TAU;
        let off = self.phase - (0.5 + place - middles);
        off - off.round()
    }

    /// Follow the carrier, whichever way up the bit is.
    fn steer(&mut self, level: f64, across: f64) {
        let power = level * level + across * across;
        if power < 1.0e-18 {
            return;
        }
        let error = level * across / power / TAU;
        self.carrier += 0.2 * error;
        self.turn += 0.012 * error / PER_BIT;
        // Not farther than the next one that listens.
        let far = 0.03 / PER_BIT;
        self.turn = (self.turn).clamp(self.middle_turn - far, self.middle_turn + far);
    }
}

/// How clearly data at the expected speed is there, whatever it says. How much
/// a signal moves in one bit time goes up and down once a bit when bits at that
/// speed are in it. For noise, a voice or another speed it does not.
#[derive(Clone, Debug)]
struct Rhythm {
    past: [(f64, f64); PER_BIT as usize],
    slot: usize,
    /// The part that goes with the bit, two ways, and all of it.
    beat: (f64, f64, f64),
    /// Bits taken so far, up to what it looks back over.
    heard: f64,
}

/// Bits that [`Rhythm`] looks back over.
const RHYTHM_BITS: f64 = 4_000.0;

impl Rhythm {
    fn new() -> Self {
        Self {
            past: [(0.0, 0.0); PER_BIT as usize],
            slot: 0,
            beat: (0.0, 0.0, 0.0),
            heard: 0.0,
        }
    }

    fn push(&mut self, value: (f64, f64)) {
        let was = std::mem::replace(&mut self.past[self.slot], value);
        let moved = (value.0 - was.0).powi(2) + (value.1 - was.1).powi(2);
        let (sin, cos) = (TAU * self.slot as f64 / PER_BIT).sin_cos();
        let part = 1.0 / (RHYTHM_BITS * PER_BIT);
        self.beat.0 += part * (moved * cos - self.beat.0);
        self.beat.1 += part * (moved * sin - self.beat.1);
        self.beat.2 += part * (moved - self.beat.2);
        self.slot = (self.slot + 1) % self.past.len();
        self.heard = (self.heard + 1.0 / PER_BIT).min(RHYTHM_BITS);
    }

    /// From 0 for none to about 0.1 for a clean signal.
    fn clear(&self) -> f64 {
        // A few bits of noise can look like anything.
        if self.heard < RHYTHM_BITS {
            return 0.0;
        }
        self.beat.0.hypot(self.beat.1) / self.beat.2.max(1.0e-30)
    }
}

/// Receives one fast signal.
#[derive(Clone, Debug)]
pub struct FastReceiver {
    /// Where the carrier is, in turns a sample. None for an FM signal.
    carrier: Option<f64>,
    mixer: f64,
    /// The filter at [`PLACES`] places between two samples, and one more.
    taps: Vec<Vec<f64>>,
    recent: VecDeque<(f64, f64)>,
    /// Samples from one filtered value to the next, and to the coming one.
    step: f64,
    until: f64,
    eyes: Vec<Eye>,
    rhythm: Rhythm,
}

impl FastReceiver {
    /// `centre_hz` is where the carrier of a BPSK signal is expected.
    pub fn new(baud: f64, centre_hz: Option<f64>, hz: f64) -> Self {
        let bit = hz / baud;
        let half = SPAN_BITS / 2.0 * bit;
        let count = (2.0 * half).ceil() as usize + 1;
        // Past the end of the signal's spectrum, and for BPSK the tuning error.
        let cutoff = if centre_hz.is_some() { 0.66 } else { 0.62 };
        let taps = (0..=PLACES)
            .map(|place| {
                let mut taps: Vec<f64> = (0..count)
                    .map(|n| {
                        let t = n as f64 - place as f64 / PLACES as f64 - half;
                        if t.abs() >= half {
                            return 0.0;
                        }
                        let x = 2.0 * cutoff * t / bit;
                        let sinc = if x.abs() < 1.0e-9 {
                            1.0
                        } else {
                            (PI * x).sin() / (PI * x)
                        };
                        sinc * (0.54 + 0.46 * (PI * t / half).cos())
                    })
                    .collect();
                let sum: f64 = taps.iter().sum();
                taps.iter_mut().for_each(|tap| *tap /= sum);
                taps
            })
            .collect();
        let mean = |bits: f64| Middle::Mean {
            now: 0.0,
            follow: 1.0 / (bits * PER_BIT),
        };
        let eyes = if centre_hz.is_some() {
            (-4..=4)
                .map(|n| Eye::new(0.08, Middle::Zero, f64::from(n) * 0.045 / PER_BIT))
                .collect()
        } else {
            // A quick one for short frames and a radio off tune, a steady one,
            // and one for plain signals.
            vec![
                Eye::new(0.1, mean(25.0), 0.0),
                Eye::new(0.05, mean(120.0), 0.0),
                Eye::new(
                    0.08,
                    Middle::Between {
                        high: 0.0,
                        low: 0.0,
                    },
                    0.0,
                ),
            ]
        };
        Self {
            carrier: centre_hz.map(|centre| centre / hz),
            mixer: 0.0,
            recent: std::iter::repeat_n((0.0, 0.0), count).collect(),
            taps,
            step: bit / PER_BIT,
            until: 0.0,
            eyes,
            rhythm: Rhythm::new(),
        }
    }

    /// How clearly data at this speed is there, from 0 to about 0.1.
    pub fn rhythm(&self) -> f64 {
        self.rhythm.clear()
    }

    /// Take a sample, and give `found` every frame that ends in it. The same
    /// frame may come more than once.
    pub fn push(&mut self, sample: f64, found: &mut dyn FnMut(Vec<u8>)) {
        self.recent.pop_front();
        self.recent.push_back(if let Some(turns) = self.carrier {
            let (sin, cos) = (TAU * self.mixer).sin_cos();
            self.mixer = (self.mixer + turns).fract();
            (sample * cos, -sample * sin)
        } else {
            (sample, 0.0)
        });
        self.until -= 1.0;
        while self.until < 0.0 {
            // The value lies this far before the newest sample.
            let place = (-self.until * PLACES as f64).round() as usize;
            let taps = &self.taps[place.min(PLACES)];
            let value = self
                .recent
                .iter()
                .rev()
                .zip(taps)
                .fold((0.0, 0.0), |sum, (value, tap)| {
                    (sum.0 + tap * value.0, sum.1 + tap * value.1)
                });
            self.rhythm.push(value);
            for eye in &mut self.eyes {
                eye.push(value, self.carrier.is_some(), found);
            }
            self.until += self.step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scrambler_and_the_change_at_every_0_can_come_in_either_order() {
        let bits: Vec<bool> = (0..400_u32).map(|n| n * n % 11 < 5).collect();
        let change = |bits: &[bool]| {
            let mut level = false;
            let sent: Vec<bool> = bits
                .iter()
                .map(|bit| {
                    level ^= !bit;
                    level
                })
                .collect();
            sent
        };
        let read = |sent: &[bool]| {
            let (mut was, mut heard) = (false, 0);
            let clear: Vec<bool> = sent
                .iter()
                .map(|high| {
                    let bit = *high == was;
                    was = *high;
                    let clear = mix(bit, heard);
                    remember(&mut heard, bit);
                    clear
                })
                .collect();
            clear
        };
        let mut changed_first = change(&bits);
        scramble(&mut changed_first);
        let mut scrambled_first = bits.clone();
        scramble(&mut scrambled_first);
        let scrambled_first = change(&scrambled_first);
        for sent in [changed_first, scrambled_first] {
            assert_eq!(read(&sent)[18..], bits[18..]);
        }
    }

    #[test]
    fn a_bit_leaves_the_middles_of_the_others_alone() {
        for n in 1..8 {
            assert!(nyquist_bit(f64::from(n)).abs() < 1.0e-9);
            assert!(cosine_bit(f64::from(n)).abs() < 1.0e-9);
        }
        assert!((nyquist_bit(0.0) - 1.0).abs() < 1.0e-9);
        // The one place where the formula divides by nothing.
        let (near, there) = (nyquist_bit(4.0 / 3.0 - 1.0e-4), nyquist_bit(4.0 / 3.0));
        assert!((near - there).abs() < 1.0e-3);
    }
}
