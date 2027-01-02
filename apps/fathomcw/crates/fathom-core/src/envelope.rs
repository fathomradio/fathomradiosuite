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

#[cfg(test)]
#[must_use]
pub fn quadrature_envelope(
    samples: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    bandwidth_hz: f32,
) -> (Vec<f32>, f32) {
    quadrature_envelope_with(samples, sample_rate, freq_hz, bandwidth_hz, false)
}

/// `sharp` adds a second, half-length average for far better rejection of a
/// loud neighbour.
#[must_use]
pub fn quadrature_envelope_with(
    samples: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    bandwidth_hz: f32,
    sharp: bool,
) -> (Vec<f32>, f32) {
    let state = QuadState::new(sample_rate, freq_hz, bandwidth_hz, sharp);
    run_real(samples, sample_rate, state)
}

/// Both averages sized so their nulls land on a loud carrier `null_hz` away.
/// A moving average of `k / null_hz` seconds has a zero at exactly that
/// offset, so the neighbour's carrier is cancelled rather than only reduced
/// by a sidelobe. Lengths stay close to the bandwidth's own.
#[must_use]
pub fn quadrature_envelope_null(
    samples: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    bandwidth_hz: f32,
    null_hz: f32,
) -> (Vec<f32>, f32) {
    let state = QuadState::nulling(sample_rate, freq_hz, bandwidth_hz, null_hz);
    run_real(samples, sample_rate, state)
}

#[must_use]
pub fn quadrature_envelope_iq_null(
    i: &[f32],
    q: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    bandwidth_hz: f32,
    null_hz: f32,
) -> (Vec<f32>, f32) {
    let state = QuadState::nulling(sample_rate, freq_hz, bandwidth_hz, null_hz);
    run_iq(i, q, sample_rate, state)
}

fn run_real(samples: &[f32], sample_rate: u32, mut state: QuadState) -> (Vec<f32>, f32) {
    let decim = decimation_for(sample_rate);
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
    sharp: bool,
) -> (Vec<f32>, f32) {
    let state = QuadState::new(sample_rate, freq_hz, bandwidth_hz, sharp);
    run_iq(i, q, sample_rate, state)
}

fn run_iq(i: &[f32], q: &[f32], sample_rate: u32, mut state: QuadState) -> (Vec<f32>, f32) {
    let decim = decimation_for(sample_rate);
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
    ring2: Vec<(f64, f64)>,
    at2: usize,
    sum2_i: f64,
    sum2_q: f64,
}

impl QuadState {
    fn new(sample_rate: u32, freq_hz: f32, bandwidth_hz: f32, sharp: bool) -> Self {
        let bw = bandwidth_hz.clamp(15.0, sample_rate as f32 * 0.45);
        let len = ((sample_rate as f32 / bw).round() as usize).max(1);
        // Sharp: a second average half as long. One moving average's
        // sidelobes fall off slowly, and a carrier 40 dB up a few hundred
        // hertz away came through a narrow look at the weak station's level.
        // It also smears the keying, which costs a fading signal its copy,
        // so it is only used beside a much louder carrier.
        let len2 = if sharp { (len / 2).max(1) } else { 1 };
        Self::with_lengths(sample_rate, freq_hz, len, len2)
    }

    fn nulling(sample_rate: u32, freq_hz: f32, bandwidth_hz: f32, null_hz: f32) -> Self {
        let bw = bandwidth_hz.clamp(15.0, sample_rate as f32 * 0.45);
        let null = null_hz.abs().max(1.0);
        let rate = sample_rate as f32;
        // Whole periods of the offset: k for the main average near 1/bw,
        // about half that for the second.
        let k = (null / bw).round().max(1.0);
        let k2 = (k / 2.0).round().max(1.0);
        let len = ((k * rate / null).round() as usize).max(1);
        let len2 = ((k2 * rate / null).round() as usize).max(1);
        Self::with_lengths(sample_rate, freq_hz, len, len2)
    }

    fn with_lengths(sample_rate: u32, freq_hz: f32, len: usize, len2: usize) -> Self {
        let dphi = f64::from(TAU) * f64::from(freq_hz) / f64::from(sample_rate.max(1));
        Self {
            cos: 1.0,
            sin: 0.0,
            step_cos: dphi.cos(),
            step_sin: dphi.sin(),
            ticks: 0,
            ring: vec![(0.0, 0.0); len],
            at: 0,
            sum_i: 0.0,
            sum_q: 0.0,
            ring2: vec![(0.0, 0.0); len2],
            at2: 0,
            sum2_i: 0.0,
            sum2_q: 0.0,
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
        if self.ring2.len() == 1 {
            return (i_avg * i_avg + q_avg * q_avg).sqrt() as f32;
        }
        let (old_i, old_q) = self.ring2[self.at2];
        self.ring2[self.at2] = (i_avg, q_avg);
        self.at2 += 1;
        if self.at2 == self.ring2.len() {
            self.at2 = 0;
        }
        self.sum2_i += i_avg - old_i;
        self.sum2_q += q_avg - old_q;
        let len2 = self.ring2.len() as f64;
        let (i_avg, q_avg) = (self.sum2_i / len2, self.sum2_q / len2);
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

    #[test]
    fn the_sharp_look_rejects_a_loud_neighbour() {
        let rate = 8_000;
        let tone: Vec<f32> = (0..rate)
            .map(|n| (TAU * 1_310.0 * n as f32 / rate as f32).cos())
            .collect();
        let leak = |sharp: bool| {
            let (env, _) = quadrature_envelope_with(&tone, rate, 1_000.0, 45.0, sharp);
            env[env.len() / 2..].iter().copied().fold(0.0f32, f32::max)
        };
        // 310 Hz away: one average lets it through at -36 dB, a 40 dB
        // station's level beside a weak one. The sharp look is far lower.
        let (plain, sharp) = (leak(false), leak(true));
        assert!(sharp < plain / 4.0 && sharp < 0.004, "{plain} {sharp}");
    }

    #[test]
    fn the_null_cancels_a_carrier_150_hz_away() {
        let rate = 8_000;
        let tone: Vec<f32> = (0..rate)
            .map(|n| (TAU * 1_150.4 * n as f32 / rate as f32).cos())
            .collect();
        let tail = |env: Vec<f32>| env[env.len() / 2..].iter().copied().fold(0.0f32, f32::max);
        let sharp = tail(quadrature_envelope_with(&tone, rate, 1_000.0, 32.0, true).0);
        // The neighbour's estimate is off by 0.4 Hz, as a real one would be.
        let null = tail(quadrature_envelope_null(&tone, rate, 1_000.0, 32.0, 150.0).0);
        // 40 dB down at least, where the sharp look lets it through near -30 dB.
        assert!(null < 0.01 && null < sharp / 4.0, "{sharp} {null}");
        // A station on frequency still reads at full height.
        let on: Vec<f32> = (0..rate)
            .map(|n| (TAU * 1_000.0 * n as f32 / rate as f32).cos())
            .collect();
        let level = tail(quadrature_envelope_null(&on, rate, 1_000.0, 32.0, 150.0).0);
        assert!((level - 1.0).abs() < 0.05, "{level}");
    }
}
