//! What WSPR, JT9 and JT4 have in common: the code, the order its bits are sent
//! in, and how a signal that was read is taken out of the audio.
//!
//! The code is convolutional with a constraint length of 32. That has far too
//! many states to follow all of them, so the receiver explores the tree of
//! messages from the most likely branch on (a stack decoder, after Zigangirov
//! and Jelinek).

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::f64::consts::TAU;

use fathomdigital_dsp::Complex32;

/// Zeros that flush the code after a message.
pub const FLUSH: usize = 31;

pub const TAPS: [u32; 2] = [0xf2d0_5351, 0xe461_3c47];

/// Where each of `count` coded bits is sent: the places from 0 to 255 with
/// their eight bits reversed, without those past the end.
pub fn places(count: usize) -> impl Iterator<Item = usize> {
    (0..=255u8)
        .map(|n| usize::from(n.reverse_bits()))
        .filter(move |&place| place < count)
}

/// The two coded bits after the register took in a bit.
fn branch(register: u32) -> [bool; 2] {
    TAPS.map(|taps| (register & taps).count_ones() % 2 == 1)
}

/// The coded bits of the last `size` bits of `message`, in the order they are
/// sent.
pub fn encode(message: u128, size: usize) -> Vec<bool> {
    let steps = size + FLUSH;
    let mut out = vec![false; 2 * steps];
    let mut register = 0u32;
    let coded = (0..steps).flat_map(|step| {
        let bit = step < size && message >> (size - 1 - step) & 1 == 1;
        register = register << 1 | u32::from(bit);
        branch(register)
    });
    for (coded, place) in coded.zip(places(2 * steps)) {
        out[place] = coded;
    }
    out
}

/// A message as far as it was explored.
#[derive(Clone, Copy)]
struct Path {
    metric: f32,
    steps: u8,
    /// The bits of the message so far, the last one lowest.
    bits: u128,
}

impl PartialEq for Path {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Path {}

impl PartialOrd for Path {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Path {
    fn cmp(&self, other: &Self) -> Ordering {
        self.metric
            .total_cmp(&other.metric)
            .then(self.steps.cmp(&other.steps))
            .then(self.bits.cmp(&other.bits))
    }
}

/// The most likely message of `size` bits for `soft`, the log-likelihood ratio
/// of each coded bit in the order they are sent. Gives up after `limit` steps.
pub fn decode(soft: &[f32], size: usize, limit: usize) -> Option<u128> {
    // For each coded bit, what it adds to the metric when it is 0 and 1. The
    // half is the rate of the code.
    let gives = |llr: f32| 0.5 - (-llr).exp().ln_1p() / std::f32::consts::LN_2;
    let gains: Vec<[f32; 2]> = places(soft.len())
        .map(|place| [gives(-soft[place]), gives(soft[place])])
        .collect();
    let mut open = BinaryHeap::with_capacity(limit + 2);
    open.push(Path {
        metric: 0.0,
        steps: 0,
        bits: 0,
    });
    for _ in 0..limit {
        let path = open.pop()?;
        let step = usize::from(path.steps);
        if step == size + FLUSH {
            return Some(path.bits);
        }
        // After the message only zeros go in.
        let zeros = (step + 1).saturating_sub(size);
        let choices = if zeros == 0 { 0..=1 } else { 0..=0 };
        for next in choices {
            let bits = if zeros == 0 {
                path.bits << 1 | next
            } else {
                path.bits
            };
            let [first, second] = branch((bits << zeros) as u32);
            open.push(Path {
                metric: path.metric
                    + gains[2 * step][usize::from(first)]
                    + gains[2 * step + 1][usize::from(second)],
                steps: path.steps + 1,
                bits,
            });
        }
    }
    None
}

/// Take a signal with the shape `wave`, of height 1, out of the audio from
/// `start` on. Gives its power. `part` is a quarter of a tone.
pub fn subtract(audio: &mut [Complex32], wave: &[Complex32], start: i64, part: usize) -> f32 {
    let at = |n: usize| usize::try_from(start + n as i64).ok();
    // The path, over a quarter of a tone at a time and then smoothed over
    // about a tone to each side.
    let path: Vec<Complex32> = wave
        .chunks(part)
        .enumerate()
        .map(|(k, wave)| {
            let sum: Complex32 = wave
                .iter()
                .enumerate()
                .filter_map(|(n, w)| Some(audio.get(at(k * part + n)?)? * w.conj()))
                .sum();
            sum / part as f32
        })
        .collect();
    let reach = 5i64;
    let weight = |d: i64| (TAU as f32 * d as f32 / (4 * (reach + 1)) as f32).cos();
    let (mut own, mut squares) = (0.0f32, 0.0f32);
    for d in -reach..=reach {
        own += weight(d);
        squares += weight(d).powi(2);
    }
    let smooth: Vec<Complex32> = (0..path.len() as i64)
        .map(|k| {
            let (mut sum, mut all) = (Complex32::default(), 0.0);
            for d in -reach..=reach {
                if let Some(value) = usize::try_from(k + d).ok().and_then(|at| path.get(at)) {
                    sum += value * weight(d);
                    all += weight(d);
                }
            }
            sum / all
        })
        .collect();
    let mean = |values: &[Complex32]| {
        values.iter().map(Complex32::norm_sqr).sum::<f32>() / values.len() as f32
    };
    // Noise is in both means, but in the smooth one only this share of it.
    let share = squares / (own * own);
    let power = (mean(&smooth) - share * mean(&path)) / (1.0 - share);
    for (n, wave) in wave.iter().enumerate() {
        let x = ((n as f32 + 0.5) / part as f32 - 0.5).clamp(0.0, (smooth.len() - 1) as f32);
        let low = x as usize;
        let high = (low + 1).min(smooth.len() - 1);
        let gain = smooth[low] * (1.0 - x.fract()) + smooth[high] * x.fract();
        if let Some(slot) = at(n).and_then(|at| audio.get_mut(at)) {
            *slot -= gain * wave;
        }
    }
    power.max(0.0)
}
