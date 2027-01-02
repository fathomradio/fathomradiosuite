//! The numbers that describe speech, from its sound.
//!
//! Every 10 ms gives 18 numbers for the shape of the spectrum, in the same
//! bands that the receiver's voice uses, the pitch, and how voiced it is. A
//! small network finds the pitch. It sees how the sound is like itself a
//! little earlier, and how the phases of the lowest 1.5 kHz went on.

use std::f32::consts::{PI, TAU};

use fathomdigital_dsp::{Complex32, Transform, Transforms};

use super::net::{Gru, Layer, Squeeze, Weights};
use super::speech::{STEP, TREBLE};
use super::{Features, PITCH};

pub(super) const BANDS: usize = 18;
/// Where the bands have their middle, in units of 200 Hz.
pub(super) const EDGES: [usize; BANDS] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 28, 34, 40,
];
/// Points of a transform in 200 Hz.
const POINTS: usize = 4;
const WINDOW: usize = 2 * STEP;
/// What the widths of the bands did to their power, taken out again.
const EVEN: [f32; BANDS] = [
    0.8, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.666_667, 0.5, 0.5, 0.5, 0.333_333, 0.25, 0.25, 0.2,
    0.166_667, 0.173_913,
];
/// Numbers of the filter that takes the shape of the spectrum out.
const ORDER: usize = 16;
const LONGEST: usize = 256;
const SHORTEST: usize = 32;
/// Pitch periods that are looked at.
const PERIODS: usize = LONGEST - SHORTEST;
/// Points of a transform in which the phase is followed.
const PHASES: usize = 30;
/// Places for the pitch in the network's answer, 60 in an octave.
const PLACES: usize = 180;
/// The pitch is found half a step later than the spectrum.
const LATER: usize = STEP / 2;

pub(super) struct Ear {
    transform: Transform,
    window: Vec<f32>,
    pitch: Pitch,
    /// The last step, with its treble raised.
    last: Vec<f32>,
    before: f32,
    phases: Vec<Complex32>,
    /// The end of what the filter has seen.
    filtered: [f32; ORDER],
    /// Without the shape of the spectrum, and that with the treble lowered.
    flat: Vec<f32>,
    low: Vec<f32>,
    flat_before: f32,
    low_state: [f32; 2],
}

impl Ear {
    pub(super) fn new(weights: &mut Weights) -> Self {
        let window = (0..WINDOW).map(|n| {
            let edge = (n.min(WINDOW - 1 - n) as f32 + 0.5) / STEP as f32;
            (PI / 2.0 * (PI / 2.0 * edge).sin().powi(2)).sin()
        });
        Self {
            transform: Transforms::default().plan(WINDOW, false),
            window: window.collect(),
            pitch: Pitch::new(weights),
            last: vec![0.0; STEP],
            before: 0.0,
            phases: vec![Complex32::default(); PHASES],
            filtered: [0.0; ORDER],
            flat: vec![0.0; LONGEST + STEP],
            low: vec![0.0; LONGEST + STEP],
            flat_before: 0.0,
            low_state: [0.0; 2],
        }
    }

    /// The features of the next [`STEP`] samples, from -1 to 1.
    pub(super) fn run(&mut self, speech: &[f32]) -> Features {
        debug_assert_eq!(speech.len(), STEP);
        let mut raised = Vec::with_capacity(STEP);
        for x in speech {
            // The networks learned from whole numbers.
            let x = (32_768.0 * x.clamp(-1.0, 1.0)).round();
            raised.push(x - TREBLE * self.before);
            self.before = x;
        }
        let spectrum = self.spectrum(&raised);
        let phases = self.follow(&spectrum);
        let (mut features, logs) = shape(&spectrum);
        let filter = filter(&logs);
        let late = [&self.last[STEP - LATER..], &raised[..STEP - LATER]].concat();
        self.flatten(&late, &filter);
        self.last = raised;
        let alike = self.alike();
        features[PITCH] = self.pitch.run(&phases, &alike);
        features[PITCH + 1] = self.voiced(features[PITCH]);
        features
    }

    fn spectrum(&self, raised: &[f32]) -> Vec<Complex32> {
        let samples = self.last.iter().chain(raised).zip(&self.window);
        let mut values: Vec<Complex32> = samples.map(|(x, w)| Complex32::from(x * w)).collect();
        self.transform.run(&mut values);
        values.truncate(WINDOW / 2 + 1);
        for v in &mut values {
            *v /= WINDOW as f32;
        }
        values
    }

    /// How far the phase of each of the lowest points went, and its level.
    fn follow(&mut self, spectrum: &[Complex32]) -> Vec<f32> {
        let level = |power: f32| ((10.0 * (1e-15 + power).log10() - 6.0) / 64.0).clamp(-1.0, 1.0);
        let mut out = vec![level(spectrum[0].re.powi(2))];
        for (now, before) in spectrum.iter().zip(&self.phases).skip(1) {
            let step = now * before.conj();
            let step = step / (1e-15 + step.norm_sqr()).sqrt();
            out.extend([step.re, step.im, level(now.norm_sqr())]);
        }
        self.phases.copy_from_slice(&spectrum[..PHASES]);
        out
    }

    /// Take the shape of the spectrum out, which leaves the pitch.
    fn flatten(&mut self, late: &[f32], filter: &[f32; ORDER]) {
        let seen = [&self.filtered[..], late].concat();
        self.filtered.copy_from_slice(&seen[STEP..]);
        self.flat.drain(..STEP);
        self.low.drain(..STEP);
        for now in seen.windows(ORDER + 1) {
            let past = now[..ORDER].iter().rev().zip(filter);
            let flat = now[ORDER] + past.map(|(x, a)| x * a).sum::<f32>();
            self.flat.push(flat + 0.7 * self.flat_before);
            self.flat_before = flat;
            // A low pass at 1.2 kHz.
            let [one, two] = self.low_state;
            let low = flat + one;
            self.low_state = [
                -0.849_46 * flat + two + 1.542_2 * low,
                flat - 0.707_81 * low,
            ];
            self.low.push(low);
        }
    }

    /// How much the newest step is like the sound one period before, for
    /// every period from the longest to the shortest.
    fn alike(&self) -> Vec<f32> {
        let power = |x: &[f32]| x.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>();
        let newest = &self.flat[LONGEST..];
        let now = power(newest);
        let mut then = power(&self.flat[..STEP]);
        let mut out = Vec::with_capacity(PERIODS);
        for (at, past) in self.flat.windows(STEP).take(PERIODS).enumerate() {
            let both: f32 = newest.iter().zip(past).map(|(a, b)| a * b).sum();
            out.push(2.0 * both / (1.0 + now + then) as f32);
            then += f64::from(self.flat[at + STEP]).powi(2) - f64::from(self.flat[at]).powi(2);
        }
        out
    }

    fn voiced(&self, pitch: f32) -> f32 {
        let period = (0.5 + 256.0 / (pitch + 1.5).exp2()).floor() as usize;
        let newest = &self.low[LONGEST..];
        let past = &self.low[LONGEST - period.min(LONGEST)..][..STEP];
        let times = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let alike = times(newest, past) / (1.0 + times(newest, newest) * times(past, past)).sqrt();
        (5.0 * alike).exp().ln_1p() / 5.0_f32.exp().ln_1p() - 0.5
    }
}

/// The features for the spectrum, and the logarithms of the power that they
/// stand for.
fn shape(spectrum: &[Complex32]) -> (Features, [f32; BANDS]) {
    let mut power = [0.0_f32; BANDS];
    for band in 0..BANDS - 1 {
        let (from, to) = (POINTS * EDGES[band], POINTS * EDGES[band + 1]);
        for (at, point) in spectrum[from..to].iter().enumerate() {
            let share = at as f32 / (to - from) as f32;
            power[band] += (1.0 - share) * point.norm_sqr();
            power[band + 1] += share * point.norm_sqr();
        }
    }
    power[0] *= 2.0;
    power[BANDS - 1] *= 2.0;
    // No band is much weaker than the one before, or than the strongest.
    let (mut most, mut follow) = (-2.0_f32, -2.0_f32);
    let logs = power.map(|p| {
        let log = (1e-2 + p).log10().max(follow - 2.5).max(most - 8.0);
        most = most.max(log);
        follow = (follow - 2.5).max(log);
        log
    });
    let mut features = [0.0; 20];
    for (i, f) in features[..BANDS].iter_mut().enumerate() {
        *f = logs.iter().enumerate().map(|(j, x)| x * wave(i, j)).sum();
    }
    features[0] -= 4.0;
    (features, logs)
}

/// One number of the cosine transform between bands and features.
fn wave(feature: usize, band: usize) -> f32 {
    let size = if feature == 0 { 0.5_f32.sqrt() } else { 1.0 };
    size * (2.0 / BANDS as f32).sqrt()
        * ((band as f32 + 0.5) * feature as f32 * PI / BANDS as f32).cos()
}

/// The filter that makes a sound with this power in the bands flat.
fn filter(logs: &[f32; BANDS]) -> [f32; ORDER] {
    let power: Vec<f32> = logs
        .iter()
        .zip(EVEN)
        .map(|(log, even)| 10.0_f32.powf(*log) * even)
        .collect();
    let mut alike = [0.0_f32; ORDER + 1];
    for band in 0..BANDS - 1 {
        let (from, to) = (POINTS * EDGES[band], POINTS * EDGES[band + 1]);
        for at in from..to {
            let share = (at - from) as f32 / (to - from) as f32;
            let here = (1.0 - share) * power[band] + share * power[band + 1];
            let sides = if at == 0 { 1.0 } else { 2.0 };
            for (lag, sum) in alike.iter_mut().enumerate() {
                let turn = TAU * (at * lag % WINDOW) as f32 / WINDOW as f32;
                *sum += sides * here * turn.cos();
            }
        }
    }
    // A floor of noise, 40 dB down, keeps the filter tame.
    alike[0] += 1e-4 * alike[0] + 26.0 / 38.0;
    for (lag, x) in alike.iter_mut().enumerate() {
        *x *= 1.0 - 6e-5 * (lag * lag) as f32;
    }
    let mut filter = [0.0; ORDER];
    let mut left = alike[0];
    for i in 0..ORDER {
        let sum: f32 = (0..i).map(|j| filter[j] * alike[i - j]).sum();
        let r = -(sum + alike[i + 1]) / left;
        let old = filter;
        for j in 0..i {
            filter[j] = old[j] + r * old[i - 1 - j];
        }
        filter[i] = r;
        left -= r * r * left;
        if left < 1e-3 * alike[0] {
            break;
        }
    }
    filter
}

/// The network that finds the pitch.
struct Pitch {
    phases: [Layer; 2],
    surfaces: [Surface; 2],
    join: Layer,
    gru: Gru,
    last: Layer,
}

impl Pitch {
    fn new(weights: &mut Weights) -> Self {
        Self {
            phases: [
                weights.layer("dense_if_upsampler_1"),
                weights.layer("dense_if_upsampler_2"),
            ],
            surfaces: [
                Surface::new(weights.layer("conv2d_1")),
                Surface::new(weights.layer("conv2d_2")),
            ],
            join: weights.layer("dense_downsampler"),
            gru: weights.gru("gru_1"),
            last: weights.layer("dense_final_upsampler"),
        }
    }

    /// Octaves above 62.5 Hz, less 1.5.
    fn run(&mut self, phases: &[f32], alike: &[f32]) -> f32 {
        let phases = self.phases[0].run(phases, Squeeze::Tanh);
        let phases = self.phases[1].run(&phases, Squeeze::Tanh);
        let seen = self.surfaces[0].run(alike);
        let seen = self.surfaces[1].run(&seen);
        let joined = self.join.run(&[seen, phases].concat(), Squeeze::Tanh);
        self.gru.run(&joined);
        let places = self.last.run(&self.gru.state, Squeeze::None);
        let mut best = (0, -1.0);
        for (at, x) in places[..PLACES].iter().enumerate() {
            if *x > best.1 {
                best = (at, *x);
            }
        }
        let (mut sum, mut all) = (0.0, 0.0);
        let near = best.0.saturating_sub(2)..(best.0 + 3).min(PLACES);
        for (at, x) in near.clone().zip(&places[near]) {
            let likely = x.exp();
            sum += likely * at as f32;
            all += likely;
        }
        sum / all / 60.0 - 1.5
    }
}

/// The same small layer at every period, over the last three steps and the
/// periods on both sides.
struct Surface {
    layer: Layer,
    /// Every channel of the last steps, the oldest first.
    steps: [Vec<f32>; SIDE],
}

const SIDE: usize = 3;

impl Surface {
    fn new(layer: Layer) -> Self {
        let size = layer.inputs() / SIDE / SIDE * PERIODS;
        Self {
            steps: std::array::from_fn(|_| vec![0.0; size]),
            layer,
        }
    }

    fn run(&mut self, input: &[f32]) -> Vec<f32> {
        self.steps.rotate_left(1);
        self.steps[SIDE - 1].copy_from_slice(input);
        let outputs = self.layer.outputs();
        let mut out = vec![0.0; outputs * PERIODS];
        let mut near = Vec::with_capacity(self.layer.inputs());
        for at in 0..PERIODS {
            near.clear();
            for channel in 0..input.len() / PERIODS {
                for step in &self.steps {
                    let row = &step[channel * PERIODS..][..PERIODS];
                    let before = if at == 0 { 0.0 } else { row[at - 1] };
                    near.extend([before, row[at], row.get(at + 1).copied().unwrap_or(0.0)]);
                }
            }
            for (channel, x) in self.layer.run(&near, Squeeze::Tanh).into_iter().enumerate() {
                out[channel * PERIODS + at] = x;
            }
        }
        out
    }
}
