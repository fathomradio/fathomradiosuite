use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::window::hann;
use crate::DspError;

/// Forward real-input FFT with reusable scratch.
///
/// Construction allocates. [`power`](Self::power) does not.
pub struct Spectrum {
    len: usize,
    fft: std::sync::Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    buf: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
}

impl Spectrum {
    /// Plan an FFT of `len` samples. `len` must be a power of two, at least 16.
    pub fn new(len: usize) -> Result<Self, DspError> {
        if len < 16 || !len.is_power_of_two() {
            return Err(DspError::BadLength(len));
        }
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(len);
        let mut window = vec![0.0; len];
        hann(&mut window);
        let scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
        Ok(Self {
            len,
            fft,
            window,
            buf: vec![Complex::default(); len],
            scratch,
        })
    }

    /// Number of positive-frequency bins, including DC and excluding Nyquist.
    #[must_use]
    pub fn bin_count(&self) -> usize {
        self.len / 2
    }

    /// Window `samples` and write magnitude-squared bins into `out`.
    ///
    /// `samples` must match the plan length. `out` must hold [`bin_count`](Self::bin_count) bins.
    pub fn power(&mut self, samples: &[f32], out: &mut [f32]) -> Result<(), DspError> {
        if samples.len() != self.len || out.len() < self.bin_count() {
            return Err(DspError::BadLength(samples.len()));
        }
        for (i, &sample) in samples.iter().enumerate() {
            self.buf[i] = Complex::new(sample * self.window[i], 0.0);
        }
        self.fft
            .process_with_scratch(&mut self.buf, &mut self.scratch);
        let scale = 1.0 / self.len as f32;
        for (bin, slot) in out.iter_mut().take(self.bin_count()).enumerate() {
            *slot = self.buf[bin].norm_sqr() * scale;
        }
        Ok(())
    }
}

/// `10 log10` of each power bin. Values below 1e-20 clamp to that floor.
pub fn power_db(power: &[f32], out: &mut [f32]) {
    for (bin, slot) in power.iter().zip(out.iter_mut()) {
        *slot = 10.0 * bin.max(1.0e-20).log10();
    }
}

/// Index of the largest finite bin.
#[must_use]
pub fn peak_bin(power: &[f32]) -> Option<usize> {
    power
        .iter()
        .enumerate()
        .filter(|(_, bin)| bin.is_finite())
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(index, _)| index)
}
