//! DC removal for live I/Q.
//!
//! A direct-conversion receiver leaks its local oscillator into the I/Q
//! output, and a sound card adds its own offset on each input. Both land at
//! 0 Hz, which on complex baseband is the middle of the band: a bright line
//! straight down the centre of the waterfall, and a false carrier for the
//! decoder. A slow running mean per channel, subtracted from each sample,
//! takes it out and leaves everything more than a few hertz from the centre
//! alone.

/// Corner of the high-pass, in hertz. Narrow enough that a CW signal a few
/// tens of hertz off the centre passes untouched.
const CORNER_HZ: f32 = 2.0;

#[derive(Clone, Debug)]
pub struct DcBlocker {
    alpha: f32,
    mean_i: f32,
    mean_q: f32,
    primed: bool,
}

impl DcBlocker {
    #[must_use]
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate.max(1) as f32;
        Self {
            alpha: 1.0 - (-2.0 * std::f32::consts::PI * CORNER_HZ / rate).exp(),
            mean_i: 0.0,
            mean_q: 0.0,
            primed: false,
        }
    }

    /// Remove the offset from both channels in place.
    pub fn process(&mut self, i: &mut [f32], q: &mut [f32]) {
        let n = i.len().min(q.len());
        if n == 0 {
            return;
        }
        if !self.primed {
            // Start from the first block's mean, so the line is gone from the
            // first row rather than fading out over the first second.
            self.mean_i = i[..n].iter().sum::<f32>() / n as f32;
            self.mean_q = q[..n].iter().sum::<f32>() / n as f32;
            self.primed = true;
        }
        let alpha = self.alpha;
        for (a, b) in i[..n].iter_mut().zip(q[..n].iter_mut()) {
            self.mean_i += alpha * (*a - self.mean_i);
            self.mean_q += alpha * (*b - self.mean_q);
            *a -= self.mean_i;
            *b -= self.mean_q;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: f32, hz: f32, n: usize, dc_i: f32, dc_q: f32) -> (Vec<f32>, Vec<f32>) {
        let w = 2.0 * std::f32::consts::PI * hz / rate;
        let i = (0..n).map(|k| 0.1 * (w * k as f32).cos() + dc_i).collect();
        let q = (0..n).map(|k| 0.1 * (w * k as f32).sin() + dc_q).collect();
        (i, q)
    }

    fn mean(x: &[f32]) -> f32 {
        x.iter().sum::<f32>() / x.len() as f32
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn removes_the_offset_and_keeps_a_nearby_carrier() {
        let rate = 192_000.0;
        let (mut i, mut q) = tone(rate, 300.0, 192_000, 0.05, -0.03);
        let mut dc = DcBlocker::new(rate as u32);
        // Feed it in blocks, as the capture does.
        for (a, b) in i.chunks_mut(3840).zip(q.chunks_mut(3840)) {
            dc.process(a, b);
        }
        let tail = 96_000;
        assert!(mean(&i[tail..]).abs() < 1e-3, "I mean {}", mean(&i[tail..]));
        assert!(mean(&q[tail..]).abs() < 1e-3, "Q mean {}", mean(&q[tail..]));
        // A carrier 300 Hz off centre keeps its level.
        let level = rms(&i[tail..]);
        assert!((level - 0.1 / 2f32.sqrt()).abs() < 0.002, "I rms {level}");
    }

    #[test]
    fn the_first_block_starts_clean() {
        let (mut i, mut q) = tone(48_000.0, 1000.0, 4800, 0.2, 0.2);
        let mut dc = DcBlocker::new(48_000);
        dc.process(&mut i, &mut q);
        assert!(mean(&i).abs() < 0.01 && mean(&q).abs() < 0.01);
    }
}
