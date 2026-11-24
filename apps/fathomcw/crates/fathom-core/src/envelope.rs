//! Quadrature envelope follower.
//!
//! A tone at `freq` is mixed to baseband with a quadrature oscillator and
//! one-pole low-passed. The magnitude is the keying envelope. Mixing by two
//! puts a unit-amplitude cosine at about unit envelope height.

use std::f32::consts::TAU;

#[must_use]
pub fn decimation_for(sample_rate: u32) -> usize {
    (sample_rate / 1_000).max(1) as usize
}

#[must_use]
pub fn quadrature_envelope(samples: &[f32], sample_rate: u32, freq_hz: f32, bandwidth_hz: f32) -> (Vec<f32>, f32) {
    let decim = decimation_for(sample_rate);
    let mut state = QuadState::new(sample_rate, freq_hz, bandwidth_hz);
    let mut acc = 0.0f32;
    let mut n = 0usize;
    let mut out = Vec::with_capacity(samples.len() / decim + 1);
    for &x in samples {
        let env = state.tick_real(x);
        acc += env;
        n += 1;
        if n == decim {
            out.push(acc / decim as f32);
            acc = 0.0;
            n = 0;
        }
    }
    if n > 0 {
        out.push(acc / n as f32);
    }
    let rate = sample_rate as f32 / decim as f32;
    (out, rate)
}

#[must_use]
pub fn quadrature_envelope_iq(
    i: &[f32],
    q: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    bandwidth_hz: f32,
) -> (Vec<f32>, f32) {
    let decim = decimation_for(sample_rate);
    let mut state = QuadState::new(sample_rate, freq_hz, bandwidth_hz);
    let mut acc = 0.0f32;
    let mut n = 0usize;
    let len = i.len().min(q.len());
    let mut out = Vec::with_capacity(len / decim + 1);
    for k in 0..len {
        let env = state.tick_iq(i[k], q[k]);
        acc += env;
        n += 1;
        if n == decim {
            out.push(acc / decim as f32);
            acc = 0.0;
            n = 0;
        }
    }
    if n > 0 {
        out.push(acc / n as f32);
    }
    (out, sample_rate as f32 / decim as f32)
}

/// The local oscillator is a rotating phasor (one complex multiply per sample)
/// instead of a `cos` + `sin` call per sample, which dominated decode time.
/// It is renormalized periodically so rounding never drifts its amplitude.
struct QuadState {
    cos: f64,
    sin: f64,
    step_cos: f64,
    step_sin: f64,
    ticks: u32,
    alpha: f32,
    i_lp: f32,
    q_lp: f32,
}

impl QuadState {
    fn new(sample_rate: u32, freq_hz: f32, bandwidth_hz: f32) -> Self {
        let bw = bandwidth_hz.clamp(15.0, sample_rate as f32 * 0.45);
        let alpha = 1.0 - (-TAU * bw / sample_rate as f32).exp();
        let dphi = f64::from(TAU) * f64::from(freq_hz) / f64::from(sample_rate.max(1));
        Self {
            cos: 1.0,
            sin: 0.0,
            step_cos: dphi.cos(),
            step_sin: dphi.sin(),
            ticks: 0,
            alpha,
            i_lp: 0.0,
            q_lp: 0.0,
        }
    }

    fn tick_real(&mut self, x: f32) -> f32 {
        let (lo, hi) = (self.cos as f32, self.sin as f32);
        self.advance(2.0 * x * lo, 2.0 * x * hi)
    }

    fn tick_iq(&mut self, i: f32, q: f32) -> f32 {
        let (lo, hi) = (self.cos as f32, self.sin as f32);
        // (i + jq) * exp(-j phase) = (i cos + q sin) + j(q cos - i sin)
        let i_m = i * lo + q * hi;
        let q_m = q * lo - i * hi;
        self.advance(i_m, q_m)
    }

    fn advance(&mut self, i_m: f32, q_m: f32) -> f32 {
        self.i_lp += self.alpha * (i_m - self.i_lp);
        self.q_lp += self.alpha * (q_m - self.q_lp);
        let c = self.cos * self.step_cos - self.sin * self.step_sin;
        let s = self.sin * self.step_cos + self.cos * self.step_sin;
        self.cos = c;
        self.sin = s;
        self.ticks += 1;
        if self.ticks == 4096 {
            self.ticks = 0;
            let norm = (c * c + s * s).sqrt();
            self.cos /= norm;
            self.sin /= norm;
        }
        (self.i_lp * self.i_lp + self.q_lp * self.q_lp).sqrt()
    }
}
