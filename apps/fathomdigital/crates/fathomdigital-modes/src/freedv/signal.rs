//! The carriers.
//!
//! There are 14, 62.5 Hz apart, from 1062.5 Hz. A symbol is 128 samples at
//! 8 kHz, and its last 32 are sent before it as well. Two symbols are a frame
//! of 40 ms. Every carrier of every symbol has two numbers, 56 in a frame, and
//! they are not bits: what they mean, a network has learned. So there is
//! nothing to know a frame by, and no pilot either. An over ends with six
//! symbols that are known.

use std::f32::consts::{PI, TAU};

use fathomdigital_dsp::Complex32;

pub(super) const RATE_HZ: u32 = 8_000;
pub(super) const CARRIERS: usize = 14;
const FIRST: usize = 17;
/// Samples of a symbol, without what is repeated.
pub(super) const BODY: usize = 128;
pub(super) const REPEATED: usize = 32;
pub(super) const SYMBOL: usize = BODY + REPEATED;
/// Numbers in a frame.
pub(super) const NUMBERS: usize = 4 * CARRIERS;
/// A symbol is read from the middle of what is repeated, to have room for
/// echoes on both sides.
const EARLY: usize = 16;
/// The network was trained with this much of it left in the phases.
const LEFT_IN: f32 = 8.0;
/// The symbols that end an over.
const END: [f32; CARRIERS] = [
    1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0, 1.0, 1.0, -1.0,
];

/// Radians a sample.
pub(super) fn turn(carrier: usize) -> f32 {
    TAU * (FIRST + carrier) as f32 / BODY as f32
}

/// The middle of the carriers.
pub(super) fn middle_hz() -> f32 {
    (FIRST as f32 + (CARRIERS - 1) as f32 / 2.0) * RATE_HZ as f32 / BODY as f32
}

/// A little more than the carriers fill.
pub(super) fn width_hz() -> f32 {
    1.2 * (CARRIERS - 1) as f32 * RATE_HZ as f32 / BODY as f32
}

pub(super) struct Carriers {
    /// One turn of a circle, as the frequencies are multiples of its step.
    circle: Vec<Complex32>,
}

impl Carriers {
    pub(super) fn new() -> Self {
        let step = TAU / BODY as f32;
        let circle = (0..BODY)
            .map(|n| Complex32::from_polar(1.0, step * n as f32))
            .collect();
        Self { circle }
    }

    fn wave(&self, carrier: usize, sample: usize) -> Complex32 {
        self.circle[(FIRST + carrier) * sample % BODY]
    }

    fn read(&self, samples: &[Complex32], carrier: usize) -> Complex32 {
        let samples = samples.iter().take(BODY).enumerate();
        samples.map(|(n, x)| x * self.wave(carrier, n).conj()).sum()
    }

    /// The numbers of a frame of two whole symbols.
    pub(super) fn numbers(&self, frame: &[Complex32]) -> Vec<f32> {
        let mut numbers = Vec::with_capacity(NUMBERS);
        for symbol in frame.chunks_exact(SYMBOL) {
            for c in 0..CARRIERS {
                let phase = Complex32::from_polar(1.0, LEFT_IN * turn(c));
                let value = self.read(&symbol[REPEATED - EARLY..], c) * phase;
                numbers.extend([value.re, value.im]);
            }
        }
        numbers
    }

    /// How much a symbol is like those that end an over, from 0 to 1.
    ///
    /// Divided by the known values, the carriers show the echoes of the path.
    /// They come soon after one another only when the values were right.
    pub(super) fn ending(&self, body: &[Complex32]) -> f32 {
        let path: Vec<Complex32> = (0..CARRIERS).map(|c| self.read(body, c) * END[c]).collect();
        let (mut near, mut all) = (0.0, 1e-12);
        for n in 0..BODY {
            let echo: Complex32 = (0..CARRIERS).map(|c| path[c] * self.wave(c, n)).sum();
            all += echo.norm_sqr();
            if !(REPEATED..BODY - REPEATED).contains(&n) {
                near += echo.norm_sqr();
            }
        }
        near / all
    }
}

/// The making of a signal.
impl Carriers {
    fn symbol(&self, values: &[Complex32]) -> Vec<Complex32> {
        let at = |n: usize| -> Complex32 {
            let all = values.iter().enumerate();
            all.map(|(c, v)| v * self.wave(c, n)).sum::<Complex32>() / BODY as f32
        };
        (BODY - REPEATED..BODY).chain(0..BODY).map(at).collect()
    }

    pub(super) fn frame(&self, numbers: &[f32]) -> Vec<Complex32> {
        let values: Vec<Complex32> = numbers
            .chunks_exact(2)
            .map(|v| Complex32::new(v[0], v[1]))
            .collect();
        let symbols = values.chunks_exact(CARRIERS);
        symbols.flat_map(|s| self.symbol(s)).collect()
    }

    pub(super) fn end(&self) -> Vec<Complex32> {
        let level = 10.0_f32.powf(-0.4) * BODY as f32 / (CARRIERS as f32).sqrt();
        let values = END.map(|v| Complex32::new(v * level * 2.0_f32.sqrt(), 0.0));
        self.symbol(&values).repeat(6)
    }
}

/// Lets one band through and nothing else. Of real audio it leaves only
/// the half of the spectrum with positive frequencies.
pub(super) struct Band {
    taps: Vec<Complex32>,
    past: Vec<f32>,
}

const TAPS: usize = 101;

impl Band {
    /// For receiving: the carriers.
    pub(super) fn new() -> Self {
        Self::around(middle_hz(), width_hz())
    }

    /// For sending: what a radio sends of speech, without the faint rest that
    /// the sudden change from symbol to symbol makes further out.
    pub(super) fn sent() -> Self {
        Self::around(1_500.0, 2_400.0)
    }

    fn around(middle_hz: f32, width_hz: f32) -> Self {
        let share = f64::from(width_hz) / f64::from(RATE_HZ);
        let turn = 2.0 * PI * middle_hz / RATE_HZ as f32;
        let taps = (0..TAPS).map(|k| {
            let level = share * super::rate::sinc(share * (k as f64 - (TAPS / 2) as f64));
            Complex32::from_polar(1.0, turn * k as f32) * level as f32
        });
        // Kept back to front, as the samples are.
        let mut taps: Vec<Complex32> = taps.collect();
        taps.reverse();
        Self {
            taps,
            past: vec![0.0; TAPS - 1],
        }
    }

    pub(super) fn run(&mut self, samples: &[f32]) -> Vec<Complex32> {
        self.past.extend_from_slice(samples);
        let heard = self.past.windows(TAPS);
        let out = heard
            .map(|w| w.iter().zip(&self.taps).map(|(x, t)| t * *x).sum())
            .collect();
        self.past.drain(..samples.len());
        out
    }
}
