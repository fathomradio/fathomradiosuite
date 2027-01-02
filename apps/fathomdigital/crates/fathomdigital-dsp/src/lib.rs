//! SIMD-friendly DSP used on the worker side of the audio rings.
//!
//! [`Spectrum`] keeps its FFT scratch buffers for the life of the plan, so a
//! column does not allocate. [`map_parallel`] farms whole decoder instances
//! out to a Rayon pool. The audio callback never calls into this crate.

#![forbid(unsafe_code)]

mod goertzel;
mod pool;
mod spectrum;
mod transform;
mod window;

pub use fathom_dsp::lowpass_taps;
pub use goertzel::goertzel_power;
pub use pool::map_parallel;
pub use rustfft::num_complex::Complex32;
pub use spectrum::{peak_bin, power_db, Spectrum};
pub use transform::{Transform, Transforms};
pub use window::hann;

use thiserror::Error;

/// A plan or a buffer had the wrong shape.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DspError {
    #[error("expected a power-of-two length of at least 16, got {0}")]
    BadLength(usize),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(len: usize, cycles: f32) -> Vec<f32> {
        (0..len)
            .map(|i| (2.0 * std::f32::consts::PI * cycles * i as f32 / len as f32).sin())
            .collect()
    }

    #[test]
    fn sine_peaks_on_its_bin() {
        let len = 1024;
        let bin = 128.0;
        let samples = tone(len, bin);
        let mut spec = Spectrum::new(len).unwrap();
        let mut power = vec![0.0; len / 2];
        spec.power(&samples, &mut power).unwrap();
        assert_eq!(peak_bin(&power), Some(bin as usize));
        let mut db = vec![0.0; power.len()];
        power_db(&power, &mut db);
        assert!(db[bin as usize].is_finite());
        assert!(db[bin as usize] > db[10]);
    }

    #[test]
    fn a_transform_and_its_inverse_give_the_values_back() {
        let mut plans = Transforms::default();
        let start: Vec<Complex32> = (0..84)
            .map(|n| Complex32::new(n as f32, 5.0 - n as f32))
            .collect();
        let mut values = start.clone();
        plans.plan(84, false).run(&mut values);
        plans.plan(84, true).run(&mut values);
        for (value, was) in values.iter().zip(&start) {
            assert!((value / 84.0 - was).norm() < 1.0e-3);
        }
    }

    #[test]
    fn goertzel_prefers_the_tone() {
        let samples = tone(1024, 128.0);
        let rate = 8_000.0;
        let on = goertzel_power(&samples, rate, 1_000.0);
        let off = goertzel_power(&samples, rate, 3_000.0);
        assert!(on > off * 20.0);
    }

    #[test]
    fn parallel_map_matches_a_serial_map() {
        let mut values: Vec<u32> = (0..64).collect();
        let got = map_parallel(&mut values, |value| *value * *value);
        let expect: Vec<u32> = (0..64).map(|value| value * value).collect();
        assert_eq!(got, expect);
    }

    #[test]
    fn short_map_stays_in_order() {
        // One item takes the serial path. Two items exercise the pool.
        let mut one = [7u32];
        let mut values = [2u32, 3];
        assert_eq!(map_parallel(&mut one, |value| *value + 1), vec![8]);
        assert_eq!(map_parallel(&mut values, |value| *value + 1), vec![3, 4]);
    }
}
