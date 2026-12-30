//! Tell a recording that holds nothing but an FM receiver's noise.
//!
//! No carrier leaves an FM receiver with steady noise. A carrier makes it
//! quieter, a tone or a bit clock stands out of it, and loud data changes how
//! its values are spread. All of them must be missing for "only noise", so a
//! weak signal, a squelch or a changed volume counts as something. Weak data at
//! a level that never changes would be missed, but a pass changes it. The limits
//! were set with made-up noise and signals, and held for 26 recorded passes.

use fathom_dsp::{Complex32, Fft, Window};

/// What is looked at, Hz: inside the audio of every receiver.
const FROM_HZ: f32 = 500.0;
const BANDS: usize = 8;
const BAND_HZ: f32 = 250.0;
/// Less than this says nothing, seconds.
const ENOUGH_S: f32 = 30.0;
/// Longer than any pass of a low orbit. What follows is not kept.
const MOST_FRAMES: usize = 100_000;
/// How far a moment may be from the middle one, dB: all bands, and one.
const ALL_DB: f32 = 1.2;
const ONE_DB: f32 = 5.0;
/// How far a line may stand above both its sides, as a ratio of power.
const LINE: f32 = 2.0;
/// Fourth moment over the squared second, 3 for Gaussian noise. The noise of
/// made-up receivers of many widths had 2.09 to 9.8, loud 9600 baud data in
/// wide audio 1.6 to 2.06.
const SPREAD: f32 = 2.05;
/// Mean square below which an input is silent, about -90 dBFS.
const SILENT: f32 = 1e-9;

/// What a recording holds, as far as it can be told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holds {
    /// Too short to say.
    Unknown,
    Silence,
    Noise,
    Something,
}

impl Holds {
    /// The word in the notes and for the page.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Unknown => "",
            Self::Silence => "silence",
            Self::Noise => "noise",
            Self::Something => "something",
        }
    }
}

pub(crate) struct Listener {
    fft: Fft,
    window: Vec<f32>,
    rate: f32,
    /// Sound for the next look.
    held: Vec<f32>,
    work: Vec<Complex32>,
    looks: Vec<Look>,
    /// The sum of every look's power, for the bins that count.
    sum: Vec<f32>,
}

struct Look {
    all: f32,
    bands: [f32; BANDS],
    spread: f32,
    power: f32,
}

impl Listener {
    /// None for a rate that has no room for the bands.
    pub(crate) fn new(rate: u32) -> Option<Self> {
        // 0.25 to 0.5 seconds.
        let n = (rate as usize / 4).next_power_of_two();
        if rate < 6_000 {
            return None;
        }
        let fft = Fft::new(n).ok()?;
        let mut window = vec![0.0; n];
        Window::Hann.periodic(&mut window);
        let rate = rate as f32;
        let bins = (BANDS as f32 * BAND_HZ / rate * n as f32) as usize;
        Some(Self {
            fft,
            window,
            rate,
            held: Vec::with_capacity(n),
            work: Vec::with_capacity(n),
            looks: Vec::new(),
            sum: vec![0.0; bins],
        })
    }

    /// Something was left out here, so what is held does not go on.
    pub(crate) fn hole(&mut self) {
        self.held.clear();
    }

    pub(crate) fn hear(&mut self, mut values: &[f32]) {
        let n = self.fft.len();
        while !values.is_empty() {
            let (now, later) = values.split_at(values.len().min(n - self.held.len()));
            self.held
                .extend(now.iter().map(|v| if v.is_finite() { *v } else { 0.0 }));
            values = later;
            if self.held.len() == n {
                if self.looks.len() < MOST_FRAMES {
                    self.look();
                }
                // Half of it again, so that nothing falls between two looks.
                self.held.drain(..n / 2);
            }
        }
    }

    fn look(&mut self) {
        let n = self.held.len() as f32;
        let mean = self.held.iter().sum::<f32>() / n;
        let (mut two, mut four) = (0.0, 0.0);
        for v in &self.held {
            let square = (v - mean) * (v - mean);
            two += square;
            four += square * square;
        }
        let power = two / n;
        self.work.clear();
        self.work.extend(
            self.held
                .iter()
                .zip(&self.window)
                .map(|(v, w)| Complex32::new((v - mean) * w, 0.0)),
        );
        self.fft.forward(&mut self.work);
        let first = (FROM_HZ / self.rate * n) as usize;
        let mut bands = [0.0; BANDS];
        let bins = self.sum.len();
        for (i, (sum, bin)) in self.sum.iter_mut().zip(&self.work[first..]).enumerate() {
            let p = bin.norm_sqr();
            *sum += p;
            bands[i * BANDS / bins] += p;
        }
        let db = |p: f32| 10.0 * p.max(1e-20).log10();
        self.looks.push(Look {
            all: db(bands.iter().sum()),
            bands: bands.map(db),
            spread: four / n / (power * power).max(1e-30),
            power,
        });
    }

    pub(crate) fn holds(&self) -> Holds {
        let seconds = self.looks.len() as f32 * self.fft.len() as f32 / 2.0 / self.rate;
        if seconds < ENOUGH_S {
            return Holds::Unknown;
        }
        if self.looks.iter().all(|l| l.power < SILENT) {
            return Holds::Silence;
        }
        let steady = |of: &dyn Fn(&Look) -> f32, limit: f32| {
            let middle = median(self.looks.iter().map(of).collect());
            self.looks.iter().all(|l| (of(l) - middle).abs() <= limit)
        };
        let noise = steady(&|l| l.all, ALL_DB)
            && (0..BANDS).all(|b| steady(&|l| l.bands[b], ONE_DB))
            && median(self.looks.iter().map(|l| l.spread).collect()) >= SPREAD
            && !self.line();
        if noise {
            Holds::Noise
        } else {
            Holds::Something
        }
    }

    /// Whether a line stands out of the average. A filter's edge does not.
    fn line(&self) -> bool {
        const SIDE: usize = 24;
        // The line itself covers a few bins through the window.
        const NEAR: usize = 4;
        (SIDE + NEAR..self.sum.len().saturating_sub(SIDE + NEAR)).any(|i| {
            let below = median(self.sum[i - NEAR - SIDE..i - NEAR].to_vec());
            let above = median(self.sum[i + NEAR + 1..=i + NEAR + SIDE].to_vec());
            self.sum[i] > LINE * below.max(above)
        })
    }
}

fn median(mut values: Vec<f32>) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: usize = 12_000;

    /// Gaussian values, the same ones each time.
    struct Dice(u64);

    impl Dice {
        fn flat(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 40) as f32 + 0.5) / (1u32 << 24) as f32
        }
        fn pair(&mut self) -> (f32, f32) {
            let r = (-2.0 * self.flat().ln()).sqrt();
            let a = TAU * self.flat();
            (r * a.cos(), r * a.sin())
        }
    }

    /// What an FM receiver gives for a signal of an amplitude and a
    /// modulation in Hz at each moment, over noise of the same power as 1.
    fn receiver(seed: u64, seconds: usize, signal: impl Fn(f32) -> (f32, f32)) -> Vec<f32> {
        let mut dice = Dice(seed);
        let (mut phase, mut was, mut low) = (0.0f32, (1.0f32, 0.0f32), 0.0f32);
        (0..seconds * RATE)
            .map(|i| {
                let (level, hz) = signal(i as f32 / RATE as f32);
                phase = (phase + TAU * hz / RATE as f32) % TAU;
                let n = dice.pair();
                let half = std::f32::consts::FRAC_1_SQRT_2;
                let now = (
                    level * phase.cos() + n.0 * half,
                    level * phase.sin() + n.1 * half,
                );
                let turn = (now.1 * was.0 - now.0 * was.1).atan2(now.0 * was.0 + now.1 * was.1);
                was = now;
                // The receiver's audio filter.
                low += 0.6 * (turn - low);
                low * 0.1
            })
            .collect()
    }

    fn holds(sound: &[f32]) -> Holds {
        let mut listener = Listener::new(RATE as u32).unwrap();
        // In blocks that fit nothing.
        sound.chunks(777).for_each(|b| listener.hear(b));
        listener.holds()
    }

    #[test]
    fn steady_noise_is_noise_and_too_little_is_not_judged() {
        for seed in 1..=6 {
            let sound = receiver(seed, 120, |_| (0.0, 0.0));
            assert_eq!(holds(&sound), Holds::Noise, "{seed}");
        }
        assert_eq!(holds(&receiver(1, 20, |_| (0.0, 0.0))), Holds::Unknown);
        assert_eq!(holds(&vec![0.0; 60 * RATE]), Holds::Silence);
        assert!(Listener::new(4_000).is_none());
    }

    #[test]
    fn a_weak_or_short_signal_is_something() {
        let at = |from: f32, to: f32, t: f32| if (from..to).contains(&t) { 1.0 } else { 0.0 };
        // A bare carrier as strong as the noise, for two seconds.
        let carrier = receiver(1, 60, |t| (at(20.0, 22.0, t), 0.0));
        assert_eq!(holds(&carrier), Holds::Something);
        // One packet of 0.4 seconds, 3 dB above it.
        let packet = receiver(2, 60, |t| {
            let tone = if ((t * 1_200.0) as u32).is_multiple_of(3) {
                1_200.0
            } else {
                2_200.0
            };
            (1.4 * at(30.0, 30.4, t), 2_500.0 * (TAU * tone * t).sin())
        });
        assert_eq!(holds(&packet), Holds::Something);
        // A tone all the time, too weak to quiet the noise.
        let tone = receiver(3, 60, |t| {
            (0.7, 1_500.0 * (TAU * 1_000.0 * (t % 1.0)).sin())
        });
        assert_eq!(holds(&tone), Holds::Something);
        // Loud data that never pauses.
        let data = receiver(6, 60, |t| {
            let bit = ((t * 1_200.0) as u32).wrapping_mul(2_654_435_761) >> 31;
            (6.0, if bit == 1 { 2_500.0 } else { -2_500.0 })
        });
        assert_eq!(holds(&data), Holds::Something);
        // A carrier that rises slowly out of the noise and sinks again.
        let pass = receiver(4, 120, |t| (0.8 * (TAU * t / 240.0).sin(), 0.0));
        assert_eq!(holds(&pass), Holds::Something);
    }

    #[test]
    fn what_was_left_out_is_not_heard_as_a_change() {
        let sound = receiver(5, 90, |_| (0.0, 0.0));
        let mut listener = Listener::new(RATE as u32).unwrap();
        for part in sound.chunks(7 * RATE + 100) {
            listener.hear(part);
            listener.hole();
        }
        assert_eq!(listener.holds(), Holds::Noise);
    }
}
