//! Waterfall lines from capture samples.

use fathom_dsp::{Complex32, Fft, Window};

use crate::Iq;

/// The level given to a bin with no power, dBFS.
const FLOOR_DB: f32 = -200.0;

/// Averaged power spectrum of a capture. A carrier at full scale reads
/// about 0 dBFS, whatever the length.
#[derive(Debug)]
pub struct Spectrum {
    fft: Fft,
    window: Vec<f32>,
    /// Power of a full-scale carrier in its bin.
    full_scale: f64,
    frame: Vec<Complex32>,
    sum: Vec<f64>,
}

impl Spectrum {
    /// `size` bins across the capture. `None` unless it is a power of two
    /// from 16 to 262144.
    #[must_use]
    pub fn new(size: usize) -> Option<Self> {
        if !(16..=262_144).contains(&size) {
            return None;
        }
        let mut window = vec![0.0; size];
        Window::Blackman.periodic(&mut window);
        let gain: f64 = window.iter().map(|&w| f64::from(w)).sum();
        Some(Self {
            fft: Fft::new(size).ok()?,
            window,
            full_scale: gain * gain,
            frame: vec![Complex32::default(); size],
            sum: vec![0.0; size],
        })
    }

    /// Bins in a line.
    #[must_use]
    pub fn size(&self) -> usize {
        self.window.len()
    }

    /// One line in dBFS from the whole frames in `samples`, lowest
    /// frequency first: bin `size / 2` is the capture centre. A short run
    /// is padded with silence, and none at all gives an empty line.
    pub fn line(&mut self, samples: &[Iq]) -> Vec<f32> {
        if samples.is_empty() {
            return Vec::new();
        }
        let size = self.size();
        self.sum.fill(0.0);
        let whole = samples.len() / size * size;
        let used = if whole == 0 {
            samples
        } else {
            &samples[..whole]
        };
        for part in used.chunks(size) {
            self.frame.fill(Complex32::default());
            for ((out, &[re, im]), &w) in self.frame.iter_mut().zip(part).zip(&self.window) {
                *out = Complex32::new(re * w, im * w);
            }
            self.fft.forward(&mut self.frame);
            for (sum, bin) in self.sum.iter_mut().zip(&self.frame) {
                *sum += f64::from(bin.norm_sqr());
            }
        }
        let scale = 1.0 / (used.len().div_ceil(size) as f64 * self.full_scale);
        let (low, high) = self.sum.split_at(size / 2);
        high.iter()
            .chain(low)
            .map(|sum| ((sum * scale).log10() * 10.0).max(f64::from(FLOOR_DB)) as f32)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(cycles: f64, level: f32, count: usize) -> Vec<Iq> {
        (0..count)
            .map(|n| {
                let a = std::f64::consts::TAU * cycles * n as f64;
                [level * a.cos() as f32, level * a.sin() as f32]
            })
            .collect()
    }

    #[test]
    fn a_carrier_reads_its_level_on_its_side_of_the_centre() {
        let mut spectrum = Spectrum::new(256).unwrap();
        for (cycles, level, want) in [(0.25, 1.0, 0.0), (-0.25, 0.1, -20.0), (0.0, 1.0, 0.0)] {
            for count in [256, 1024, 1100] {
                let line = spectrum.line(&tone(cycles, level, count));
                let peak = (0..256)
                    .max_by(|&a, &b| line[a].total_cmp(&line[b]))
                    .unwrap();
                assert_eq!(peak as f64, 128.0 + cycles * 256.0);
                assert!((line[peak] - want).abs() < 0.1, "{}", line[peak]);
                // The far side is dark: positive and negative are apart.
                assert!(line[(peak + 128) % 256] < want - 60.0);
            }
        }
    }

    #[test]
    fn silence_and_short_runs_are_finite() {
        let mut spectrum = Spectrum::new(64).unwrap();
        assert!(spectrum.line(&[]).is_empty());
        assert_eq!(spectrum.line(&[[0.0, 0.0]; 64]), vec![FLOOR_DB; 64]);
        let short = spectrum.line(&tone(0.25, 1.0, 10));
        assert_eq!(short.len(), 64);
        assert!(short.iter().all(|v| v.is_finite()));
        for bad in [0, 8, 100, 524_288] {
            assert!(Spectrum::new(bad).is_none());
        }
    }
}
