//! Blind I/Q gain and phase correction.
//!
//! A quadrature receiver's I and Q paths never match exactly. When Q has
//! gain `g` relative to I and leads it by `90° + φ` instead of 90°, every
//! signal at `+f` leaves a mirror image at `−f`, attenuated by the image
//! rejection ratio
//!
//! ```text
//! IRR = (1 + 2 g cos φ + g²) / (1 − 2 g cos φ + g²)
//! ```
//!
//! A 1 dB, 5° mismatch gives only about 24 dB, so a strong carrier's
//! image looks like a real weak one to the decoder.
//!
//! The corrector assumes that what the receiver sees, taken over a fraction
//! of a second, has as much power in I as in Q and no correlation between
//! them, which holds for noise and for any mix of carriers at different
//! offsets. It keeps running averages of I², Q² and I·Q and makes Q
//! orthogonal to I and equal to it in power:
//!
//! ```text
//! Q' = k₂ (Q − k₁ I),  k₁ = E[IQ] / E[I²],  k₂ = √(E[I²] / (E[Q²] − k₁² E[I²]))
//! ```
//!
//! For the mismatch above that gives back `sin(ωt)` from
//! `g sin(ωt + φ)` exactly. I is never changed, so signal levels and
//! offsets stay where they were.
//!
//! The correction starts only after a quarter of a second of input, and
//! only while the estimate is plausible for real hardware: within ±3 dB and
//! ±10°. Outside that, for example with one channel dead or the cable
//! swapped for audio, it passes the input through unchanged and says so.
//! Reset it when the centre frequency, input or sample rate changes.

/// Seconds the running averages remember.
const TIME_CONSTANT_S: f32 = 0.5;
/// Seconds of input before any correction is applied.
const WARM_UP_S: f32 = 0.25;
/// Largest gain mismatch corrected, dB.
const MAX_GAIN_DB: f32 = 3.0;
/// Largest phase mismatch corrected, degrees.
const MAX_PHASE_DEG: f32 = 10.0;

/// What the corrector has measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IqImbalance {
    /// Q's amplitude relative to I.
    pub gain: f32,
    /// Q's phase error from quadrature, degrees (`φ` above).
    pub phase_deg: f32,
    /// Image rejection of the uncorrected input, dB.
    pub image_rejection_db: f32,
    /// True when the correction is being applied: warmed up and within the
    /// plausible range.
    pub correcting: bool,
}

/// Measures and removes I/Q gain and phase mismatch.
#[derive(Clone, Debug)]
pub struct IqBalancer {
    rate: f32,
    ii: f64,
    qq: f64,
    iq: f64,
    seen: u64,
    enabled: bool,
}

impl IqBalancer {
    /// A corrector for `sample_rate` complex samples per second.
    #[must_use]
    pub fn new(sample_rate: u32) -> Self {
        Self {
            rate: sample_rate.max(1) as f32,
            ii: 0.0,
            qq: 0.0,
            iq: 0.0,
            seen: 0,
            enabled: true,
        }
    }

    /// Turn the correction on or off. Measurement continues either way, so
    /// diagnostics still show the image rejection.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Forget everything measured, as after a retune or a change of input.
    pub fn reset(&mut self) {
        self.ii = 0.0;
        self.qq = 0.0;
        self.iq = 0.0;
        self.seen = 0;
    }

    fn warmed_up(&self) -> bool {
        self.seen as f32 >= WARM_UP_S * self.rate
    }

    /// The current estimate; `None` before any input or with no power.
    #[must_use]
    pub fn estimate(&self) -> Option<IqImbalance> {
        if self.seen == 0 || self.ii <= 0.0 || self.qq <= 0.0 {
            return None;
        }
        let gain = (self.qq / self.ii).sqrt();
        let sin_phi = (self.iq / (self.ii * self.qq).sqrt()).clamp(-1.0, 1.0);
        let phi = sin_phi.asin();
        let num = 1.0 + 2.0 * gain * phi.cos() + gain * gain;
        let den = (1.0 - 2.0 * gain * phi.cos() + gain * gain).max(1e-12);
        let gain_db = 20.0 * gain.log10();
        let plausible = gain_db.abs() <= f64::from(MAX_GAIN_DB)
            && phi.to_degrees().abs() <= f64::from(MAX_PHASE_DEG);
        Some(IqImbalance {
            gain: gain as f32,
            phase_deg: phi.to_degrees() as f32,
            image_rejection_db: (10.0 * (num / den).log10()) as f32,
            correcting: self.enabled && self.warmed_up() && plausible,
        })
    }

    /// Measure the block, then correct Q in place when the estimate allows.
    pub fn process(&mut self, i: &[f32], q: &mut [f32]) {
        let n = i.len().min(q.len());
        if n == 0 {
            return;
        }
        let (mut sii, mut sqq, mut siq) = (0.0f64, 0.0f64, 0.0f64);
        for (&a, &b) in i[..n].iter().zip(&q[..n]) {
            let (a, b) = (f64::from(a), f64::from(b));
            sii += a * a;
            sqq += b * b;
            siq += a * b;
        }
        let count = n as f64;
        // Weight the block by its length against the time constant, and
        // average plainly until that much input has been seen.
        let tau = f64::from(TIME_CONSTANT_S * self.rate);
        let total = self.seen as f64 + count;
        let w = if total <= tau {
            count / total
        } else {
            1.0 - (-count / tau).exp()
        };
        self.ii += w * (sii / count - self.ii);
        self.qq += w * (sqq / count - self.qq);
        self.iq += w * (siq / count - self.iq);
        self.seen += n as u64;

        let Some(est) = self.estimate() else {
            return;
        };
        if !est.correcting {
            return;
        }
        let k1 = self.iq / self.ii;
        let rest = self.qq - k1 * k1 * self.ii;
        if rest <= 0.0 {
            return;
        }
        let k2 = (self.ii / rest).sqrt();
        let (k1, k2) = (k1 as f32, k2 as f32);
        for (&a, b) in i[..n].iter().zip(&mut q[..n]) {
            *b = k2 * (*b - k1 * a);
        }
    }
}

/// Correct a whole recording: measure all of it first, then correct all
/// of it, so the start is corrected too. Returns the corrected Q and the
/// estimate; Q is returned unchanged when the estimate is implausible.
#[must_use]
pub fn balance_recording(
    i: &[f32],
    q: &[f32],
    sample_rate: u32,
) -> (Vec<f32>, Option<IqImbalance>) {
    let n = i.len().min(q.len());
    let mut bal = IqBalancer::new(sample_rate);
    bal.set_enabled(false);
    let mut scratch = q[..n].to_vec();
    for (ci, cq) in i[..n].chunks(4096).zip(scratch.chunks_mut(4096)) {
        bal.process(ci, cq);
    }
    let estimate = bal.estimate();
    bal.set_enabled(true);
    let mut out = q[..n].to_vec();
    for (ci, cq) in i[..n].chunks(4096).zip(out.chunks_mut(4096)) {
        bal.process(ci, cq);
    }
    (
        out,
        estimate.map(|e| IqImbalance {
            correcting: bal.estimate().is_some_and(|after| after.correcting),
            ..e
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: u32 = 48_000;

    /// A tone at `freq` (negative for below the centre) with Q given
    /// `gain` and an extra `phase_deg` lead, plus light noise.
    fn tone(freq: f32, gain: f32, phase_deg: f32, secs: f32) -> (Vec<f32>, Vec<f32>) {
        let n = (secs * RATE as f32) as usize;
        let phi = phase_deg.to_radians();
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut noise = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            ((seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 1e-3
        };
        let mut i = Vec::with_capacity(n);
        let mut q = Vec::with_capacity(n);
        for k in 0..n {
            let w = TAU * freq * k as f32 / RATE as f32;
            i.push(0.5 * w.cos() + noise());
            q.push(gain * 0.5 * (w + phi).sin() + noise());
        }
        (i, q)
    }

    /// Power at `freq`, by a single-bin DFT of the complex signal.
    fn power_at(i: &[f32], q: &[f32], freq: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (k, (&a, &b)) in i.iter().zip(q).enumerate() {
            let w = -f64::from(TAU) * f64::from(freq) * k as f64 / f64::from(RATE);
            let (c, s) = (w.cos(), w.sin());
            re += f64::from(a) * c - f64::from(b) * s;
            im += f64::from(a) * s + f64::from(b) * c;
        }
        let n = i.len() as f64;
        ((re * re + im * im) / (n * n)) as f32
    }

    fn run(i: &[f32], q: &mut [f32], bal: &mut IqBalancer) {
        for (ci, cq) in i.chunks(1024).zip(q.chunks_mut(1024)) {
            bal.process(ci, cq);
        }
    }

    fn db(x: f32) -> f32 {
        10.0 * x.log10()
    }

    #[test]
    fn mirror_image_drops_and_the_signal_stays() {
        for (gain, phase) in [(1.122, 5.0), (0.891, -5.0), (1.2, 8.0), (1.0, 3.0)] {
            let (i, q) = tone(3_000.0, gain, phase, 1.5);
            let mut fixed = q.clone();
            let mut bal = IqBalancer::new(RATE);
            run(&i, &mut fixed, &mut bal);
            // Compare the last second, after warm-up.
            let tail = i.len() - RATE as usize;
            let before = db(power_at(&i[tail..], &q[tail..], 3_000.0))
                - db(power_at(&i[tail..], &q[tail..], -3_000.0));
            let after = db(power_at(&i[tail..], &fixed[tail..], 3_000.0))
                - db(power_at(&i[tail..], &fixed[tail..], -3_000.0));
            let est = bal.estimate().unwrap();
            assert!(est.correcting);
            assert!((est.gain - gain).abs() < 0.01, "{gain}: {est:?}");
            assert!((est.phase_deg - phase).abs() < 0.2, "{phase}: {est:?}");
            assert!(
                (est.image_rejection_db - before).abs() < 0.5,
                "estimate {} measured {before}",
                est.image_rejection_db
            );
            assert!(before < 32.0, "{gain}/{phase}: {before}");
            assert!(after > 55.0, "{gain}/{phase}: {before} -> {after}");
            // The wanted signal keeps its level within 0.1 dB.
            let level = db(power_at(&i[tail..], &fixed[tail..], 3_000.0));
            assert!((level - db(0.25)).abs() < 0.1, "{level}");
        }
    }

    #[test]
    fn a_balanced_input_is_left_alone() {
        let (i, q) = tone(-2_000.0, 1.0, 0.0, 1.0);
        let mut fixed = q.clone();
        let mut bal = IqBalancer::new(RATE);
        run(&i, &mut fixed, &mut bal);
        let worst = q
            .iter()
            .zip(&fixed)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 2e-3, "{worst}");
        assert!(bal.estimate().unwrap().image_rejection_db > 50.0);
    }

    #[test]
    fn nothing_changes_during_warm_up() {
        let (i, q) = tone(3_000.0, 1.2, 8.0, 0.2);
        let mut fixed = q.clone();
        let mut bal = IqBalancer::new(RATE);
        run(&i, &mut fixed, &mut bal);
        assert_eq!(fixed, q);
        assert!(!bal.estimate().unwrap().correcting);
    }

    #[test]
    fn implausible_mismatch_passes_through() {
        // 6 dB and 20°: a fault, not a receiver to correct.
        for (gain, phase) in [(2.0, 2.0), (1.0, 20.0)] {
            let (i, q) = tone(3_000.0, gain, phase, 1.0);
            let mut fixed = q.clone();
            let mut bal = IqBalancer::new(RATE);
            run(&i, &mut fixed, &mut bal);
            assert_eq!(fixed, q, "{gain}/{phase}");
            assert!(!bal.estimate().unwrap().correcting);
        }
    }

    #[test]
    fn disabled_measures_without_correcting() {
        let (i, q) = tone(3_000.0, 1.122, 5.0, 1.0);
        let mut fixed = q.clone();
        let mut bal = IqBalancer::new(RATE);
        bal.set_enabled(false);
        run(&i, &mut fixed, &mut bal);
        assert_eq!(fixed, q);
        let est = bal.estimate().unwrap();
        assert!(!est.correcting);
        assert!(est.image_rejection_db < 30.0);
    }

    #[test]
    fn reset_forgets_and_waits_again() {
        let (i, q) = tone(3_000.0, 1.122, 5.0, 1.0);
        let mut fixed = q.clone();
        let mut bal = IqBalancer::new(RATE);
        run(&i, &mut fixed, &mut bal);
        assert!(bal.estimate().unwrap().correcting);
        bal.reset();
        assert_eq!(bal.estimate(), None);
        let mut again = q[..4_800].to_vec();
        bal.process(&i[..4_800], &mut again);
        assert_eq!(again, q[..4_800]);
    }

    #[test]
    fn a_whole_recording_is_corrected_from_its_first_sample() {
        let (i, q) = tone(3_000.0, 1.122, 5.0, 1.0);
        let (fixed, est) = balance_recording(&i, &q, RATE);
        let est = est.unwrap();
        assert!(est.correcting);
        // (1 + 2g cos φ + g²) / (1 − 2g cos φ + g²) for 1 dB and 5°.
        assert!((est.image_rejection_db - 22.83).abs() < 0.2, "{est:?}");
        // The first 0.1 s is corrected too, unlike a live corrector that
        // is still warming up.
        let head = 4_800;
        let after = db(power_at(&i[..head], &fixed[..head], 3_000.0))
            - db(power_at(&i[..head], &fixed[..head], -3_000.0));
        assert!(after > 50.0, "{after}");
        // Implausible input comes back unchanged.
        let (i, q) = tone(3_000.0, 2.0, 2.0, 1.0);
        let (same, est) = balance_recording(&i, &q, RATE);
        assert_eq!(same, q);
        assert!(!est.unwrap().correcting);
    }

    #[test]
    fn silence_and_empty_blocks_are_harmless() {
        let mut bal = IqBalancer::new(RATE);
        bal.process(&[], &mut []);
        assert_eq!(bal.estimate(), None);
        let mut q = vec![0.0; 48_000];
        bal.process(&vec![0.0; 48_000], &mut q);
        assert_eq!(bal.estimate(), None);
        assert!(q.iter().all(|&x| x == 0.0));
    }
}

#[cfg(test)]
mod cost {
    use super::IqBalancer;

    /// Run with `cargo test --release -p fathom-core iqbal::cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing, release builds only"]
    fn cpu_at_192k() {
        const RATE: u32 = 192_000;
        let secs = 20;
        let i: Vec<f32> = (0..RATE as usize)
            .map(|k| (k as f32 * 0.37).sin())
            .collect();
        let q: Vec<f32> = (0..RATE as usize)
            .map(|k| (k as f32 * 0.37 + 1.3).sin() * 1.1)
            .collect();
        let mut bal = IqBalancer::new(RATE);
        let mut buf = q.clone();
        let start = std::time::Instant::now();
        for _ in 0..secs {
            buf.copy_from_slice(&q);
            for (ci, cq) in i.chunks(4096).zip(buf.chunks_mut(4096)) {
                bal.process(ci, cq);
            }
        }
        let used = start.elapsed().as_secs_f64() / f64::from(secs);
        eprintln!("I/Q balance at 192 kHz: {:.2}% of one core", used * 100.0);
    }
}
