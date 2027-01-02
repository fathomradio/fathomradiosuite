//! Speech from the numbers that describe it.
//!
//! Every 10 ms has 18 numbers for the shape of the spectrum, one for the pitch
//! and one for how voiced it is. A network writes 40 samples at a time and
//! looks at one pitch period before them.

use super::net::{Conv, Gru, Layer, Squeeze, Weights};
use super::{Features, PITCH, SPEECH_HZ, STEP_S};

/// Samples for one set of features.
pub(super) const STEP: usize = (SPEECH_HZ as f32 * STEP_S) as usize;
const PART: usize = 40;
const PARTS: usize = STEP / PART;
/// The longest pitch period.
const PAST: usize = 256;
const SHORTEST: usize = 32;
/// What the network writes has its treble raised.
pub(super) const TREBLE: f32 = 0.85;

pub(super) struct Voice {
    periods: Layer,
    first: Layer,
    over_time: Conv,
    second: Layer,
    loudness: Layer,
    start: Conv,
    start_gate: Layer,
    pitch_gates: Layer,
    grus: [(Gru, Layer); 3],
    join: Layer,
    join_gate: Layer,
    last: Layer,
    past: Vec<f32>,
    before: f32,
    /// The pitch is used one step later than the rest.
    period: usize,
}

impl Voice {
    pub(super) fn new(weights: &mut Weights) -> Self {
        let mut gru = |n: u8| {
            (
                weights.gru(&format!("sig_net_gru{n}")),
                weights.layer(&format!("sig_net_gru{n}_glu_gate")),
            )
        };
        let grus = [gru(1), gru(2), gru(3)];
        let mut voice = Self {
            grus,
            periods: weights.layer("cond_net_pembed"),
            first: weights.layer("cond_net_fdense1"),
            over_time: weights.conv("cond_net_fconv1", 64, 1),
            second: weights.layer("cond_net_fdense2"),
            loudness: weights.layer("sig_net_cond_gain_dense"),
            start: weights.conv("sig_net_fwc0_conv", 80 + 2 * PART + 4, 1),
            start_gate: weights.layer("sig_net_fwc0_glu_gate"),
            pitch_gates: weights.layer("sig_net_gain_dense_out"),
            join: weights.layer("sig_net_skip_dense"),
            join_gate: weights.layer("sig_net_skip_glu_gate"),
            last: weights.layer("sig_net_sig_dense_out"),
            past: vec![0.0; PAST],
            before: 0.0,
            period: 0,
        };
        voice.forget();
        voice
    }

    /// Begin again. It has to have seen some silence before it can go on from
    /// it.
    pub(super) fn forget(&mut self) {
        self.over_time.forget();
        self.start.forget();
        for (gru, _) in &mut self.grus {
            gru.forget();
        }
        self.past.fill(0.0);
        let silence = [0.0; 20];
        let mut plan = Vec::new();
        for _ in 0..5 {
            self.period = period(&silence);
            plan = self.plan(&silence, self.period);
        }
        for part in plan.chunks_exact(plan.len() / PARTS) {
            self.write(part);
            self.past.fill(0.0);
        }
        self.before = 0.0;
    }

    /// The next 10 ms.
    pub(super) fn say(&mut self, features: &Features) -> Vec<f32> {
        let next = period(features);
        let plan = self.plan(features, next);
        let mut speech = Vec::with_capacity(STEP);
        for part in plan.chunks_exact(plan.len() / PARTS) {
            for sample in self.write(part) {
                self.before = sample + TREBLE * self.before;
                speech.push(self.before);
            }
        }
        self.period = next;
        speech
    }

    fn plan(&mut self, features: &Features, period: usize) -> Vec<f32> {
        let row = period.saturating_sub(SHORTEST).min(223);
        let input = [features, self.periods.column(row)].concat();
        let first = self.first.run(&input, Squeeze::Tanh);
        let seen = self.over_time.run(&first);
        self.second.run(&seen, Squeeze::Tanh)
    }

    fn write(&mut self, plan: &[f32]) -> Vec<f32> {
        let loud = self.loudness.run(plan, Squeeze::None)[0].exp();
        let quiet = 1.0 / (1e-5 + loud);
        let level = |x: f32| (quiet * x).clamp(-1.0, 1.0);
        // One period back, and two samples more on each side.
        let mut at = PAST as isize - self.period as isize - 2;
        let mut again = Vec::with_capacity(PART + 4);
        for _ in 0..PART + 4 {
            again.push(level(self.past[at.max(0) as usize]));
            at += 1;
            if at == PAST as isize {
                at -= self.period as isize;
            }
        }
        let newest: Vec<f32> = self.past[PAST - PART..].iter().map(|x| level(*x)).collect();
        let started = self.start.run(&[plan, &again, &newest].concat());
        let started = self.start_gate.gate(&started);
        let gates = self.pitch_gates.run(&started, Squeeze::Sigmoid);
        let with_past = |values: &[f32], gate: f32| -> Vec<f32> {
            let again = again[2..2 + PART].iter().map(|x| gate * x);
            values
                .iter()
                .copied()
                .chain(again)
                .chain(newest.iter().copied())
                .collect()
        };
        let mut values = started.clone();
        let mut seen = Vec::new();
        for ((gru, gate), pitch) in self.grus.iter_mut().zip(&gates) {
            gru.run(&with_past(&values, *pitch));
            values = gate.gate(&gru.state);
            seen.extend_from_slice(&values);
        }
        seen.extend(started);
        let joined = self.join.run(&with_past(&seen, gates[3]), Squeeze::Tanh);
        let mut out = self.last.run(&self.join_gate.gate(&joined), Squeeze::Tanh);
        for x in &mut out {
            *x *= loud;
        }
        self.past.drain(..PART);
        self.past.extend_from_slice(&out);
        out
    }
}

/// The pitch period in samples.
fn period(features: &Features) -> usize {
    (0.5 + 256.0 / (features[PITCH] + 1.5).exp2()).floor() as usize
}
