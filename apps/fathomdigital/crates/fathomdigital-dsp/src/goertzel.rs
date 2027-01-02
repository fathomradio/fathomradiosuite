use std::f32::consts::PI;

/// Power of `freq` in `samples`, estimated with a single Goertzel bin.
///
/// `sample_rate` and `samples` must be non-empty. A bad rate returns 0.
#[must_use]
pub fn goertzel_power(samples: &[f32], sample_rate: f32, freq: f32) -> f32 {
    let n = samples.len();
    if n == 0 || !sample_rate.is_finite() || sample_rate <= 0.0 || !freq.is_finite() {
        return 0.0;
    }
    let k = (n as f32 * freq / sample_rate).round();
    let coeff = 2.0 * (2.0 * PI * k / n as f32).cos();
    let mut s1 = 0.0;
    let mut s2 = 0.0;
    for &sample in samples {
        let s0 = sample + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    s1 * s1 + s2 * s2 - coeff * s1 * s2
}
