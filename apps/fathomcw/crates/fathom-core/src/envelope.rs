//! Quadrature envelope follower.
//!
//! A tone at `freq` is mixed to baseband with a quadrature oscillator and
//! averaged over `1 / bandwidth` seconds. That moving average is close to a
//! matched filter for a keyed carrier; the one-pole low-pass it replaced let
//! in about twice the noise at the same bandwidth, because its skirt never
//! closes. The magnitude is the keying envelope. Mixing by two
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
    ring: Vec<(f32, f32)>,
    at: usize,
    sum_i: f64,
    sum_q: f64,
}

impl QuadState {
    fn new(sample_rate: u32, freq_hz: f32, bandwidth_hz: f32) -> Self {
        let bw = bandwidth_hz.clamp(15.0, sample_rate as f32 * 0.45);
        let dphi = f64::from(TAU) * f64::from(freq_hz) / f64::from(sample_rate.max(1));
        Self {
            cos: 1.0,
            sin: 0.0,
            step_cos: dphi.cos(),
            step_sin: dphi.sin(),
            ticks: 0,
            ring: vec![(0.0, 0.0); ((sample_rate as f32 / bw).round() as usize).max(1)],
            at: 0,
            sum_i: 0.0,
            sum_q: 0.0,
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
        let (old_i, old_q) = self.ring[self.at];
        self.ring[self.at] = (i_m, q_m);
        self.at += 1;
        if self.at == self.ring.len() {
            self.at = 0;
        }
        self.sum_i += f64::from(i_m) - f64::from(old_i);
        self.sum_q += f64::from(q_m) - f64::from(old_q);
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
        let len = self.ring.len() as f64;
        let (i_avg, q_avg) = (self.sum_i / len, self.sum_q / len);
        (i_avg * i_avg + q_avg * q_avg).sqrt() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_off_frequency_by_the_bandwidth_is_rejected() {
        let rate = 8_000;
        let tone = |hz: f32| -> Vec<f32> {
            (0..rate)
                .map(|n| (TAU * hz * n as f32 / rate as f32).cos())
                .collect()
        };
        let level = |hz: f32| {
            let (env, _) = quadrature_envelope(&tone(hz), rate, 1_000.0, 32.0);
            env[env.len() / 2..].iter().sum::<f32>() / (env.len() / 2) as f32
        };
        let on = level(1_000.0);
        assert!((on - 1.0).abs() < 0.05, "{on}");
        // One bandwidth away sits in the moving average's null.
        let off = level(1_032.0);
        assert!(off < 0.05, "{off}");
    }
}
