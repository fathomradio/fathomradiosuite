//! What lies beneath a station that was read: another one on nearly the same
//! frequency.
//!
//! No filter parts two stations 15 Hz apart, since the keying of each is
//! wider than that. But the louder one can be read, and then all of it is
//! known but its level and phase. A steady carrier keeps its phase from mark
//! to mark, so both are averaged over about a second, where the other
//! station turns round many times and cancels. Then the louder one is taken
//! away, and what is left is read like any other audio.
//!
//! [`crate::cancel`] does the same for a carrier 30 dB over everything near
//! it, whose marks can be measured on a 2 ms look. Here the two stations may
//! be 6 dB apart, so the marks are judged by their phase as well.

type C = (f64, f64);

/// What is left is given at about this rate, with the station taken away at
/// [`CENTRE_HZ`]: enough for the widest look of the reader.
const RATE: u32 = 2_000;
pub(crate) const CENTRE_HZ: f32 = 500.0;
/// Another station is looked for this far from the one taken away.
const REACH_HZ: f64 = 70.0;
/// The noise is measured this far away.
const NOISE_HZ: (f64, f64) = (110.0, 240.0);
/// A peak must stand this far over the noise, in magnitude.
const CLEAR: f64 = 4.0;
/// The louder station's level and phase are averaged over this long.
const HOLD_SEC: f64 = 1.0;
/// Its carrier is looked for this far from the detector's frequency.
const TONE_HZ: f64 = 6.0;
/// How long its edges may take, in seconds.
const RISES_SEC: [f64; 4] = [0.001, 0.003, 0.005, 0.008];

/// The audio round a station, and what is left without it.
pub(crate) struct Beneath {
    all: Vec<C>,
    left: Vec<C>,
    /// A dit of the station that was taken away.
    dit: f64,
    fine_rate: f64,
    pub rate: u32,
    /// Where the station that was taken away really was, in hertz.
    pub tone_hz: f32,
    /// Offsets from it, the clearest first.
    pub peaks: Vec<f32>,
}

/// `at` gives a sample as a complex number: twice the value for real audio.
/// `None` when nothing stands out once the station at `freq_hz` is gone.
pub(crate) fn beneath(
    count: usize,
    at: impl Fn(usize) -> C,
    sample_rate: u32,
    freq_hz: f32,
    wpm: f32,
) -> Option<Beneath> {
    let step = (sample_rate / RATE).max(1) as usize;
    let rate = f64::from(sample_rate) / step as f64;
    let mut z = baseband(count, at, sample_rate, freq_hz, step);
    if (z.len() as f64) < 2.0 * rate || !(5.0..=60.0).contains(&wpm) {
        return None;
    }
    let off = tone(&z, rate);
    turn(&mut z, -off / rate);
    let dit = 1.2 / f64::from(wpm) * rate;
    let left = without_keyed(&z, dit, rate)?;
    let peaks = peaks(&left, rate);
    if peaks.is_empty() {
        return None;
    }
    Some(Beneath {
        all: z,
        left,
        dit,
        fine_rate: rate,
        rate: rate.round() as u32,
        tone_hz: freq_hz + off as f32,
        peaks: peaks.iter().map(|&f| f as f32).collect(),
    })
}

impl Beneath {
    /// What is left, as audio with the place of the station at
    /// [`CENTRE_HZ`].
    pub fn left(&self) -> Vec<f32> {
        self.audio(&self.left)
    }

    fn audio(&self, z: &[C]) -> Vec<f32> {
        let mut z = z.to_vec();
        turn(&mut z, f64::from(CENTRE_HZ) / self.fine_rate);
        z.iter().map(|z| z.0 as f32).collect()
    }

    /// Once the one beneath was read `off` hertz away at `wpm`, each is known
    /// better without the other: the audio without the one beneath, and then
    /// the audio without the first.
    pub fn apart(&self, off: f32, wpm: f32) -> Option<(Vec<f32>, Vec<f32>)> {
        let rate = self.fine_rate;
        let mut under = self.left.clone();
        turn(&mut under, -f64::from(off) / rate);
        // To a fraction of a hertz, as for the first.
        let more = tone(&under, rate);
        turn(&mut under, -more / rate);
        let mut rest = without_keyed(&under, 1.2 / f64::from(wpm) * rate, rate)?;
        turn(&mut rest, (f64::from(off) + more) / rate);
        // What was left, less the rest, is the one beneath alone.
        let first: Vec<C> = self
            .all
            .iter()
            .zip(self.left.iter().zip(&rest))
            .map(|(a, (l, r))| (a.0 - l.0 + r.0, a.1 - l.1 + r.1))
            .collect();
        let gone = without_keyed(&first, self.dit, rate)?;
        let second: Vec<C> = self
            .all
            .iter()
            .zip(first.iter().zip(&gone))
            .map(|(a, (f, g))| (a.0 - f.0 + g.0, a.1 - f.1 + g.1))
            .collect();
        Some((self.audio(&first), self.audio(&second)))
    }
}

/// Moves everything up by `cycles` per value.
fn turn(z: &mut [C], cycles: f64) {
    for (n, v) in z.iter_mut().enumerate() {
        let (s, c) = (std::f64::consts::TAU * (cycles * n as f64).fract()).sin_cos();
        *v = (v.0 * c - v.1 * s, v.0 * s + v.1 * c);
    }
}

/// Mixed down and thinned out through a Hann window four outputs long, whose
/// nulls lie where other carriers would fold onto this one.
fn baseband(
    count: usize,
    at: impl Fn(usize) -> C,
    sample_rate: u32,
    freq_hz: f32,
    step: usize,
) -> Vec<C> {
    let turn = std::f64::consts::TAU * f64::from(freq_hz) / f64::from(sample_rate);
    let (step_cos, step_sin) = (turn.cos(), turn.sin());
    let long = 4 * step;
    let weights: Vec<f64> = (0..long)
        .map(|k| {
            let x = (k as f64 + 0.5) / long as f64;
            (1.0 - (std::f64::consts::TAU * x).cos()) / long as f64
        })
        .collect();
    // Output k is centred on the middle of its own `step` samples, and the
    // audio is silent outside the recording.
    let lead = 2 * step - step / 2;
    let mut mixed = vec![(0.0, 0.0); lead + count + long];
    let (mut c, mut s) = (1.0f64, 0.0f64);
    for (n, out) in mixed[lead..lead + count].iter_mut().enumerate() {
        let (x, y) = at(n);
        *out = (x * c + y * s, y * c - x * s);
        let next = c * step_cos - s * step_sin;
        s = s * step_cos + c * step_sin;
        c = next;
        if n % 4096 == 4095 {
            let norm = c.hypot(s);
            c /= norm;
            s /= norm;
        }
    }
    (0..count / step)
        .map(|k| {
            let part = &mixed[k * step..k * step + long];
            part.iter()
                .zip(&weights)
                .fold((0.0, 0.0), |acc: C, (v, w)| {
                    (acc.0 + v.0 * w, acc.1 + v.1 * w)
                })
        })
        .collect()
}

/// The carrier itself, in hertz: the keying spreads evenly round it.
fn tone(z: &[C], rate: f64) -> f64 {
    let thin = (rate / 100.0).round() as usize;
    let slow: Vec<C> = z.chunks(thin).map(sum).collect();
    let slow_rate = rate / thin as f64;
    let piece = slow_rate as usize;
    let power = |hz: f64| -> f64 {
        let turn: Vec<C> = (0..piece)
            .map(|n| {
                let (s, c) = (-std::f64::consts::TAU * hz * n as f64 / slow_rate).sin_cos();
                (c, s)
            })
            .collect();
        slow.chunks(piece)
            .map(|part| {
                let s = part.iter().zip(&turn).fold((0.0, 0.0), |acc: C, (v, t)| {
                    (acc.0 + v.0 * t.0 - v.1 * t.1, acc.1 + v.0 * t.1 + v.1 * t.0)
                });
                s.0 * s.0 + s.1 * s.1
            })
            .sum()
    };
    let steps = (TONE_HZ / 0.2) as i32;
    (-steps..=steps)
        .map(|k| f64::from(k) * 0.2)
        .map(|hz| (power(hz), hz))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(0.0, |(_, hz)| hz)
}

fn sum(z: &[C]) -> C {
    z.iter()
        .fold((0.0, 0.0), |acc, v| (acc.0 + v.0, acc.1 + v.1))
}

/// Each value averaged over `len` of its neighbors.
fn smooth(z: &[C], len: usize) -> Vec<C> {
    let mut total = Vec::with_capacity(z.len() + 1);
    total.push((0.0, 0.0));
    for v in z {
        let last: C = total[total.len() - 1];
        total.push((last.0 + v.0, last.1 + v.1));
    }
    let half = len / 2;
    (0..z.len())
        .map(|n| {
            let (a, b) = (n.saturating_sub(half), (n + half + 1).min(z.len()));
            let len = (b - a) as f64;
            (
                (total[b].0 - total[a].0) / len,
                (total[b].1 - total[a].1) / len,
            )
        })
        .collect()
}

/// The keyed station's level and phase at each moment, from its marks around
/// it.
fn carrier(z: &[C], keyed: &[f64], rate: f64) -> Vec<C> {
    let len = (HOLD_SEC * rate / 2.0) as usize;
    let over: Vec<C> = z
        .iter()
        .zip(keyed)
        .map(|(z, k)| (z.0 * k, z.1 * k))
        .collect();
    let weight: Vec<C> = keyed.iter().map(|k| (k * k, 0.0)).collect();
    // Twice, which weighs what is close more.
    let over = smooth(&smooth(&over, len), len);
    let weight = smooth(&smooth(&weight, len), len);
    over.iter()
        .zip(&weight)
        .map(|(o, w)| {
            let w = w.0.max(1e-3);
            (o.0 / w, o.1 / w)
        })
        .collect()
}

/// Where the key is down, as starts and ends.
type Marks = Vec<(f64, f64)>;

/// How far the key is down at a moment, with edges of `rise`.
fn paint(marks: &Marks, count: usize, rise: f64) -> Vec<f64> {
    let mut out = vec![0.0; count];
    for &mark in marks {
        let from = (mark.0 - rise).floor().max(0.0) as usize;
        let to = ((mark.1 + rise).ceil().max(0.0) as usize).min(count);
        for (n, v) in out.iter_mut().enumerate().take(to).skip(from) {
            *v = f64::max(*v, down(mark, n as f64, rise));
        }
    }
    out
}

fn down(mark: (f64, f64), n: f64, rise: f64) -> f64 {
    let ramp = |t: f64| {
        let x = t / rise + 0.5;
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        0.5 - 0.5 * (std::f64::consts::PI * x).cos()
    };
    ramp(n - mark.0).min(ramp(mark.1 - n))
}

/// Runs over half, without holes and blips shorter than `shortest`.
fn marks_of(value: &[f64], shortest: usize) -> Marks {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut from = None;
    for (n, &v) in value.iter().chain(std::iter::once(&0.0)).enumerate() {
        match (from, v > 0.5) {
            (None, true) => from = Some(n),
            (Some(a), false) => {
                match runs.last_mut() {
                    Some(last) if a - last.1 < shortest => last.1 = n,
                    _ => runs.push((a, n)),
                }
                from = None;
            }
            _ => {}
        }
    }
    runs.retain(|r| r.1 - r.0 >= shortest);
    runs.iter().map(|&(a, b)| (a as f64, b as f64)).collect()
}

/// `z` without the station whose carrier it was mixed down by.
fn without_keyed(z: &[C], dit: f64, rate: f64) -> Option<Vec<C>> {
    let look = smooth(z, (0.6 * dit) as usize);
    let shortest = (0.4 * dit) as usize;
    let mut sizes: Vec<f64> = look.iter().map(|v| v.0.hypot(v.1)).collect();
    let loud: Vec<f64> = sizes.clone();
    let at = sizes.len() * 9 / 10;
    sizes.select_nth_unstable_by(at, f64::total_cmp);
    let level = sizes[at];
    if level <= 0.0 {
        return None;
    }
    let rough: Vec<f64> = loud.iter().map(|v| v / level).collect();
    let rise = 0.005 * rate;
    let mut marks = marks_of(&rough, shortest);
    // The other station's marks look like this one's until the phase of this
    // one is known, and that comes from its marks.
    for _ in 0..3 {
        if marks.len() < 6 {
            return None;
        }
        let steady = carrier(z, &paint(&marks, z.len(), rise), rate);
        let along: Vec<f64> = look
            .iter()
            .zip(&steady)
            .map(|(z, c)| {
                let p = (c.0 * c.0 + c.1 * c.1).max(1e-3 * level * level);
                (z.0 * c.0 + z.1 * c.1) / p
            })
            .collect();
        marks = marks_of(&along, shortest);
    }
    if marks.len() < 6 {
        return None;
    }
    let left = |marks: &Marks, rise: f64| -> (Vec<C>, Vec<C>) {
        let keyed = paint(marks, z.len(), rise);
        let steady = carrier(z, &keyed, rate);
        let left = z
            .iter()
            .zip(&steady)
            .zip(&keyed)
            .map(|((z, c), k)| (z.0 - c.0 * k, z.1 - c.1 * k))
            .collect();
        (left, steady)
    };
    let mut best_rise = rise;
    for _ in 0..2 {
        let steady = left(&marks, best_rise).1;
        settle_edges(z, &steady, &mut marks, best_rise, 0.3 * dit, rate);
        best_rise = RISES_SEC
            .iter()
            .map(|r| r * rate)
            .map(|r| (power(&left(&marks, r).0), r))
            .min_by(|a, b| a.0.total_cmp(&b.0))?
            .1;
    }
    Some(left(&marks, best_rise).0)
}

fn power(z: &[C]) -> f64 {
    z.iter().map(|v| v.0 * v.0 + v.1 * v.1).sum()
}

/// Moves each edge to where the least is left over round it.
fn settle_edges(z: &[C], steady: &[C], marks: &mut Marks, rise: f64, most: f64, rate: f64) {
    let step = (rate / 1_000.0).max(1.0);
    let steps = (most / step) as i32;
    for place in marks.iter_mut() {
        for end in [false, true] {
            let mark = *place;
            let edge = if end { mark.1 } else { mark.0 };
            let from = (edge - most - rise).max(0.0) as usize;
            let to = ((edge + most + rise).max(0.0) as usize).min(z.len());
            let moved = |by: f64| {
                if end {
                    (mark.0, mark.1 + by)
                } else {
                    (mark.0 + by, mark.1)
                }
            };
            let cost = |by: f64| -> f64 {
                let mark = moved(by);
                (from..to)
                    .map(|n| {
                        let k = down(mark, n as f64, rise);
                        (z[n].0 - steady[n].0 * k).powi(2) + (z[n].1 - steady[n].1 * k).powi(2)
                    })
                    .sum()
            };
            let best = (-steps..=steps)
                .map(|s| f64::from(s) * step)
                .map(|by| (cost(by), by))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, by)) = best {
                let to = moved(by);
                if to.1 - to.0 > rise {
                    *place = to;
                }
            }
        }
    }
}

/// Offsets of the carriers that stand clear of the noise, the clearest first.
fn peaks(z: &[C], rate: f64) -> Vec<f64> {
    const APART_HZ: f64 = 4.0;
    // Only what is within 250 Hz is looked at.
    let thin = (rate / 500.0) as usize;
    let z: Vec<C> = z.chunks_exact(thin).map(sum).collect();
    let rate = rate / thin as f64;
    let long = (0.128 * rate) as usize;
    let window: Vec<f64> = (0..long)
        .map(|n| {
            let x = (n as f64 + 0.5) / long as f64;
            0.5 - 0.5 * (std::f64::consts::TAU * x).cos()
        })
        .collect();
    // The loud end of the frames, so gaps do not pull a carrier down.
    let level = |hz: f64| -> f64 {
        let turn: Vec<C> = window
            .iter()
            .enumerate()
            .map(|(n, w)| {
                let (s, c) = (-std::f64::consts::TAU * hz * n as f64 / rate).sin_cos();
                (w * c, w * s)
            })
            .collect();
        let mut all: Vec<f64> = (0..z.len().saturating_sub(long))
            .step_by(long / 2)
            .map(|from| {
                let s = z[from..from + long]
                    .iter()
                    .zip(&turn)
                    .fold((0.0, 0.0), |acc: C, (z, t)| {
                        (acc.0 + z.0 * t.0 - z.1 * t.1, acc.1 + z.0 * t.1 + z.1 * t.0)
                    });
                s.0.hypot(s.1)
            })
            .collect();
        if all.is_empty() {
            return 0.0;
        }
        let at = all.len() * 8 / 10;
        all.select_nth_unstable_by(at, f64::total_cmp);
        all[at]
    };
    let mut noise: Vec<f64> = Vec::new();
    let mut hz = NOISE_HZ.0;
    while hz <= NOISE_HZ.1 {
        noise.push(level(hz));
        noise.push(level(-hz));
        hz += 12.0;
    }
    noise.sort_unstable_by(f64::total_cmp);
    let noise = noise[noise.len() / 2];
    let steps = (REACH_HZ / APART_HZ) as i32;
    let near: Vec<(f64, f64)> = (-steps..=steps)
        .map(|k| f64::from(k) * APART_HZ)
        .map(|hz| (hz, level(hz)))
        .collect();
    let mut found: Vec<(f64, f64)> = (1..near.len() - 1)
        .filter(|&k| {
            let l = near[k].1;
            l > CLEAR * noise && l >= near[k - 1].1 && l > near[k + 1].1
        })
        .map(|k| {
            // The top of a parabola through the three.
            let (a, b, c) = (near[k - 1].1, near[k].1, near[k + 1].1);
            let bend = a - 2.0 * b + c;
            let by = if bend < 0.0 {
                0.5 * (a - c) / bend
            } else {
                0.0
            };
            (near[k].0 + by * APART_HZ, b)
        })
        .collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.into_iter().map(|(hz, _)| hz).collect()
}
