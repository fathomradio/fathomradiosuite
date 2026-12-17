use std::f32::consts::PI;

/// Fill `out` with a symmetric Hann window. The endpoints are zero when
/// `out.len() > 1`.
pub fn hann(out: &mut [f32]) {
    let n = out.len();
    if n == 0 {
        return;
    }
    if n == 1 {
        out[0] = 1.0;
        return;
    }
    let scale = 2.0 * PI / (n - 1) as f32;
    for (i, sample) in out.iter_mut().enumerate() {
        *sample = 0.5 - 0.5 * (scale * i as f32).cos();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_are_zero_and_the_window_is_symmetric() {
        let mut window = vec![0.0; 16];
        hann(&mut window);
        assert!(window[0].abs() < 1.0e-6);
        assert!(window[15].abs() < 1.0e-6);
        for i in 0..16 {
            assert!((window[i] - window[15 - i]).abs() < 1.0e-6);
        }
        assert!(window[8] > 0.9);
    }
}
