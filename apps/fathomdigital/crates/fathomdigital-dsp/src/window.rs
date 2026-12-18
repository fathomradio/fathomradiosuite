use fathom_dsp::Window;

/// Fill `out` with a symmetric Hann window, from the shared `fathom-dsp`
/// window. The endpoints are zero when `out.len() > 1`.
pub fn hann(out: &mut [f32]) {
    Window::Hann.symmetric(out);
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

    #[test]
    fn matches_the_symmetric_hann_definition() {
        for n in [1_usize, 2, 17, 1024] {
            let mut window = vec![0.0; n];
            hann(&mut window);
            for (i, &weight) in window.iter().enumerate() {
                let expect = if n == 1 {
                    1.0
                } else {
                    let phase = 2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64;
                    (0.5 - 0.5 * phase.cos()) as f32
                };
                assert!((weight - expect).abs() < 1.0e-6, "n={n} i={i}");
            }
        }
    }
}
