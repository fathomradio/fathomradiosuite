//! Overlapping spectra of the audio around a place.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use fathomdigital_core::SampleRate;
use fathomdigital_dsp::{lowpass_taps, Complex32, Transform, Transforms};

use super::TonesConfig;

pub(super) struct Spectra {
    reverse: bool,
    taps: Vec<f32>,
    history: Vec<Complex32>,
    at: usize,
    turn: Complex32,
    turning: Complex32,
    /// Input samples to a sample of the output, and until the next one.
    tick: f64,
    wait: f64,
    newest: VecDeque<Complex32>,
    window: Vec<f32>,
    /// Samples from one spectrum to the next, and until it.
    hop: usize,
    left: usize,
    transform: Transform,
    points: Vec<Complex32>,
}

impl Spectra {
    /// Mix to zero and bring to `slow` samples a second, which has to hold
    /// `edge` Hz either way. A spectrum of `size` points is made of as many of
    /// the newest samples as `window` has, every `hop` samples.
    pub(super) fn new(
        config: &TonesConfig,
        rate: SampleRate,
        slow: f64,
        edge: f64,
        window: Vec<f32>,
        hop: usize,
        size: usize,
    ) -> Self {
        let hz = f64::from(rate.hz());
        // Flat up to the edge, and gone where the lower rate would fold.
        let length = (3.3 * hz / (slow - 2.0 * edge)).ceil() as usize | 1;
        let cutoff = slow / 2.0 / hz;
        let taps =
            lowpass_taps(cutoff.min(0.49) as f32, length.max(3)).unwrap_or_else(|_| vec![1.0]);
        let angle = -TAU * config.centre_hz / hz;
        Self {
            reverse: config.reverse,
            history: vec![Complex32::default(); 2 * taps.len()],
            taps,
            at: 0,
            turn: Complex32::new(1.0, 0.0),
            turning: Complex32::new(angle.cos() as f32, angle.sin() as f32),
            tick: hz / slow,
            wait: 0.0,
            newest: vec![Complex32::default(); window.len()].into(),
            window,
            hop,
            left: hop,
            transform: Transforms::default().plan(size, false),
            points: vec![Complex32::default(); size],
        }
    }

    /// Whether there is a new spectrum.
    pub(super) fn push(&mut self, sample: f32) -> bool {
        let sample = if sample.is_finite() { sample } else { 0.0 };
        let length = self.taps.len();
        let mixed = self.turn * sample;
        self.turn *= self.turning;
        self.history[self.at] = mixed;
        self.history[self.at + length] = mixed;
        self.at = (self.at + 1) % length;
        if self.at == 0 {
            self.turn /= self.turn.norm();
        }
        self.wait -= 1.0;
        if self.wait > 0.0 {
            return false;
        }
        self.wait += self.tick;
        let run = &self.history[self.at..self.at + length];
        let value: Complex32 = run.iter().zip(&self.taps).map(|(x, tap)| x * tap).sum();
        self.newest.pop_front();
        let value = if self.reverse { value.conj() } else { value };
        self.newest.push_back(value);
        self.left -= 1;
        if self.left > 0 {
            return false;
        }
        self.left = self.hop;
        self.points.fill(Complex32::default());
        for ((point, value), part) in (self.points.iter_mut()).zip(&self.newest).zip(&self.window) {
            *point = value * part;
        }
        self.transform.run(&mut self.points);
        true
    }

    /// The point so many from the middle.
    pub(super) fn at(&self, off: isize) -> Complex32 {
        self.points[off.rem_euclid(self.points.len() as isize) as usize]
    }
}
