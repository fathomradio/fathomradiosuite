//! Take a loud keyed carrier out of the audio.
//!
//! A station keyed with square or sharp edges splatters: every edge of a
//! +40 dB carrier throws a burst of energy hundreds of hertz either side,
//! well over a weak station 150 Hz away. No filter on the weak station gets
//! rid of it, because the burst sits on the weak station's own frequency.
//!
//! But the splatter is nothing more than the loud station's own keyed tone,
//! and that tone is easy to measure: it is 30 dB or more over everything
//! near it. So measure it (where each mark starts and ends, to a fraction of
//! a sample, its phasor through each mark, and the shape of its edges,
//! averaged over all of them) and subtract it, splatter and all.

/// The phasor is read through a boxcar this long, in seconds: short enough
/// to see an edge, long enough to stand over the noise.
const LOOK_SEC: f32 = 0.002;
/// The keyed level is this quantile of the phasor's size.
const LEVEL_QUANTILE: f32 = 0.95;
/// Marks and spaces shorter than this, in seconds, are noise.
const SHORTEST_SEC: f32 = 0.006;
/// Edge shapes are measured and painted this far either side, in seconds.
const EDGE_SEC: f32 = 0.008;
/// Too few edges to average a shape from.
const FEWEST_EDGES: usize = 8;
/// The carrier left after the subtraction must be at least this far down
/// (power ratio), or the carrier was not a clean keyed tone and the audio is
/// left alone.
const LEFT_OVER: f64 = 0.03;

/// Another loud carrier this far away, in hertz, is nulled in the phasor.
/// Closer, the null would blur the edges; farther, the look already holds it
/// under a tenth.
const NULL_FROM_HZ: f32 = 120.0;
const NULL_TO_HZ: f32 = 1_500.0;

/// The phasor is read at about this rate, at most: it only has to see a
/// 2 ms edge. At 192 kHz that keeps a minute's phasor to 15 MB instead of
/// 180, and every pass over it twelve times shorter.
const PHASOR_RATE: u32 = 16_000;

/// Samples per phasor block at `sample_rate`.
pub(crate) fn phasor_step(sample_rate: u32) -> usize {
    (sample_rate / PHASOR_RATE).max(1) as usize
}

/// `samples` with the keyed carrier at `freq_hz` subtracted, or `None` when
/// it does not key cleanly enough to take out.
///
/// `others` are the other loud carriers: a 2 ms look lets a carrier a few
/// hundred hertz away through at a fifth of its size, which, as loud as this
/// one, spoils both the marks and the check that this one came out. The look
/// is followed by a boxcar one cycle of that carrier's offset long, which
/// nulls it.
pub(crate) fn cancel_carrier(
    samples: &[f32],
    sample_rate: u32,
    freq_hz: f32,
    others: &[f32],
) -> Option<Vec<f32>> {
    let sr = sample_rate as f32;
    // The phasor is kept in blocks of `step` samples; positions in it are
    // block indices, and a block's centre is `step * k + centre` samples.
    let step = phasor_step(sample_rate);
    let centre = (step as f64 - 1.0) / 2.0;
    let to_samples = |at: f64| at * step as f64 + centre;
    let look = ((LOOK_SEC * sr / step as f32).round() as usize).max(3) | 1;
    let block_rate = sr / step as f32;
    let nulls: Vec<usize> = others
        .iter()
        .map(|f| (f - freq_hz).abs())
        .filter(|&off| (NULL_FROM_HZ..=NULL_TO_HZ).contains(&off))
        // Odd, so it stays centred: within half a sample of a whole cycle,
        // which still holds the other carrier 25 dB down.
        .map(|off| ((block_rate / off - 1.0) / 2.0).round() as usize * 2 + 1)
        .filter(|&len| len >= 3)
        .collect();
    let smooth = |z: &[(f64, f64)]| -> Vec<(f64, f64)> {
        nulls
            .iter()
            .fold(boxcar(z, look), |z, &len| boxcar(&z, len))
    };
    let start_omega = std::f64::consts::TAU * f64::from(freq_hz) / f64::from(sr);
    let mut omega = start_omega;
    // The detector's frequency can be a few hertz off; a mark's phasor
    // turns by that much, so fit it from the phase steps through the marks.
    // The audio is mixed down once; a retune of a few hertz only turns each
    // block on (a block is far shorter than a cycle of the offset).
    let blocks = mix(samples, omega, step);
    let retuned = |omega: f64| -> Vec<(f64, f64)> {
        let turn = (start_omega - omega) * step as f64;
        let (step_cos, step_sin) = (turn.cos(), turn.sin());
        let (mut c, mut s) = (
            (turn / step as f64 * centre).cos(),
            (turn / step as f64 * centre).sin(),
        );
        blocks
            .iter()
            .enumerate()
            .map(|(k, &(x, y))| {
                let out = (x * c - y * s, x * s + y * c);
                let nc = c * step_cos - s * step_sin;
                s = s * step_cos + c * step_sin;
                c = nc;
                if k % 4096 == 4095 {
                    let norm = (c * c + s * s).sqrt();
                    c /= norm;
                    s /= norm;
                }
                out
            })
            .collect()
    };
    let mut phasor = smooth(&blocks);
    // The mix at the last fitted frequency, kept for the check at the end.
    let mut mixed = Vec::new();
    for _ in 0..2 {
        let level = quantile(&phasor, LEVEL_QUANTILE)?;
        let lag = look * 2;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for n in lag..phasor.len() {
            let (a, b) = (phasor[n], phasor[n - lag]);
            if mag(a) > 0.7 * level && mag(b) > 0.7 * level {
                re += a.0 * b.0 + a.1 * b.1;
                im += a.1 * b.0 - a.0 * b.1;
            }
        }
        if re == 0.0 && im == 0.0 {
            return None;
        }
        omega += im.atan2(re) / (lag * step) as f64;
        // Each of these is as long as the audio; the old one is let go
        // before its replacement is made.
        drop(std::mem::take(&mut mixed));
        mixed = retuned(omega);
        drop(std::mem::take(&mut phasor));
        phasor = smooth(&mixed);
    }
    let block_count = blocks.len();
    drop(blocks);
    let level = quantile(&phasor, LEVEL_QUANTILE)?;
    let in_blocks = find_marks(&phasor, level, (SHORTEST_SEC * sr) as usize / step);
    if in_blocks.len() < FEWEST_EDGES {
        return None;
    }
    let marks: Vec<(f64, f64)> = in_blocks
        .iter()
        .map(|&(a, b)| (to_samples(a), to_samples(b)))
        .collect();
    // Each mark's phasor from its middle, clear of both edges.
    let reach = (EDGE_SEC * sr).round() as usize;
    let phasors: Vec<(f64, f64)> = in_blocks
        .iter()
        .map(|&(start, end)| {
            let (a, b) = (start.floor() as usize + look, end.ceil() as usize);
            let b = b.saturating_sub(look).max(a + 1).min(phasor.len());
            let a = a.min(b - 1);
            let n = (b - a) as f64;
            let s = phasor[a..b]
                .iter()
                .fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
            (s.0 / n, s.1 / n)
        })
        .collect();
    // The edge shapes, fitted over every edge. In the raw mix the noise and
    // the weak stations average away; the image at twice the tone does not
    // (it is as loud as the carrier), so it is fitted too: a real carrier's
    // mix is g (m + conj(m) e^{-2j omega n}), with g the edge's shape. The
    // mix is worked out only beside the edges, at the full rate.
    let (step_cos, step_sin) = (omega.cos(), omega.sin());
    let shape = |rising: bool| -> Vec<f64> {
        let mut sum = vec![0.0f64; 2 * reach + 2];
        let mut count = vec![0.0f64; 2 * reach + 2];
        for (k, &(start, end)) in marks.iter().enumerate() {
            let at = if rising { start } else { end };
            if !at.is_finite() {
                continue;
            }
            let m = phasors[k];
            let p = m.0 * m.0 + m.1 * m.1;
            if p <= 0.0 {
                continue;
            }
            let first = (at - reach as f64).ceil().max(0.0) as usize;
            let last = ((at + reach as f64).floor() as usize).min(samples.len() - 1);
            // e^{-2j arg m}, and the tone's phase turned on sample by sample.
            let r = p.sqrt();
            let (mc, ms) = (m.0 / r, m.1 / r);
            let image = (mc * mc - ms * ms, -2.0 * mc * ms);
            let (mut sin, mut cos) = (omega * first as f64).sin_cos();
            for (n, &x) in samples.iter().enumerate().take(last + 1).skip(first) {
                let x = 2.0 * f64::from(x);
                let z = (x * cos, -x * sin);
                // u = z conj(m) / |m|^2 = g (1 + e^{j theta}),
                // theta = -2 omega n - 2 arg m
                let u = ((z.0 * m.0 + z.1 * m.1) / p, (z.1 * m.0 - z.0 * m.1) / p);
                let twice = (cos * cos - sin * sin, -2.0 * cos * sin);
                let turn = (
                    twice.0 * image.0 - twice.1 * image.1,
                    twice.0 * image.1 + twice.1 * image.0,
                );
                let a = (1.0 + turn.0, turn.1);
                let next = cos * step_cos - sin * step_sin;
                sin = sin * step_cos + cos * step_sin;
                cos = next;
                let num = a.0 * u.0 + a.1 * u.1;
                let den = a.0 * a.0 + a.1 * a.1;
                // Where this sample sits from the edge, between two bins.
                let t = n as f64 - at + reach as f64;
                let j = t.floor() as usize;
                let fr = t - t.floor();
                for (bin, w) in [(j, 1.0 - fr), (j + 1, fr)] {
                    if bin < sum.len() {
                        sum[bin] += w * num;
                        count[bin] += w * den;
                    }
                }
            }
        }
        sum.truncate(2 * reach + 1);
        count.truncate(2 * reach + 1);
        let mut out: Vec<f64> = sum
            .iter()
            .zip(&count)
            .map(|(s, &c)| {
                if c > 0.0 {
                    (s / c).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect();
        // Pin the ends: off before a rising edge, on after it.
        let (off, on) = if rising { (0.0, 1.0) } else { (1.0, 0.0) };
        let quarter = reach / 2;
        for v in &mut out[..quarter] {
            *v = off;
        }
        for v in &mut out[2 * reach + 1 - quarter..] {
            *v = on;
        }
        out
    };
    let rise = shape(true);
    let fall = shape(false);
    let mut cleaned = samples.to_vec();
    // What was taken out, mixed down as the audio was, so what is left at
    // the carrier needs no second pass over the whole recording.
    let mut taken = vec![(0.0f64, 0.0f64); block_count];
    for (k, &(start, end)) in marks.iter().enumerate() {
        let m = phasors[k];
        let lo = (start - reach as f64).max(0.0) as usize;
        let hi = ((end + reach as f64) as usize).min(samples.len());
        if lo >= hi {
            continue;
        }
        let (mut c, mut sn) = ((omega * lo as f64).cos(), (omega * lo as f64).sin());
        for (n, out) in cleaned.iter_mut().enumerate().take(hi).skip(lo) {
            let up = gain(&rise, n as f64 - start, reach);
            let down = gain(&fall, n as f64 - end, reach);
            let g = up.min(down);
            if g > 0.0 {
                // Re(g m e^{j omega n})
                let v = g * (m.0 * c - m.1 * sn);
                *out -= v as f32;
                if let Some(t) = taken.get_mut(n / step) {
                    t.0 += 2.0 * v * c / step as f64;
                    t.1 -= 2.0 * v * sn / step as f64;
                }
            }
            let nc = c * step_cos - sn * step_sin;
            sn = sn * step_cos + c * step_sin;
            c = nc;
        }
    }
    // Did it come out? What is left at the carrier, against what was there.
    // `taken` becomes what is left over, in place.
    for (t, a) in taken.iter_mut().zip(&mixed) {
        *t = (a.0 - t.0, a.1 - t.1);
    }
    drop(mixed);
    let left_over = taken;
    let after = smooth(&left_over);
    drop(left_over);
    let (mut was, mut left) = (0.0f64, 0.0f64);
    for &(start, end) in &in_blocks {
        let (a, b) = (start as usize + look, (end as usize).saturating_sub(look));
        for n in a..b.min(after.len()) {
            was += mag(phasor[n]).powi(2);
            left += mag(after[n]).powi(2);
        }
    }
    (was > 0.0 && left < LEFT_OVER * was).then_some(cleaned)
}

/// The edge shape at `offset` samples from the edge (between samples too),
/// 0 or 1 beyond it.
fn gain(shape: &[f64], offset: f64, reach: usize) -> f64 {
    let i = offset + reach as f64;
    if i <= 0.0 {
        shape[0]
    } else if i >= (shape.len() - 1) as f64 {
        shape[shape.len() - 1]
    } else {
        let (k, fr) = (i.floor() as usize, i - i.floor());
        shape[k] * (1.0 - fr) + shape[k + 1] * fr
    }
}

fn mag(z: (f64, f64)) -> f64 {
    (z.0 * z.0 + z.1 * z.1).sqrt()
}

/// Twice the samples turned down by `omega` per sample: the carrier's
/// phasor, plus everything else. Averaged over blocks of `step` samples.
fn mix(samples: &[f32], omega: f64, step: usize) -> Vec<(f64, f64)> {
    let (step_cos, step_sin) = (omega.cos(), omega.sin());
    let (mut c, mut s) = (1.0f64, 0.0f64);
    let mut out = Vec::with_capacity(samples.len() / step);
    let (mut acc, mut count) = ((0.0f64, 0.0f64), 0usize);
    for (n, &x) in samples.iter().enumerate() {
        let x = 2.0 * f64::from(x);
        acc.0 += x * c;
        acc.1 -= x * s;
        count += 1;
        if count == step {
            out.push((acc.0 / step as f64, acc.1 / step as f64));
            acc = (0.0, 0.0);
            count = 0;
        }
        let nc = c * step_cos - s * step_sin;
        s = s * step_cos + c * step_sin;
        c = nc;
        if n % 4096 == 4095 {
            let norm = (c * c + s * s).sqrt();
            c /= norm;
            s /= norm;
        }
    }
    out
}

/// A centred moving average `len` samples long (odd).
fn boxcar(z: &[(f64, f64)], len: usize) -> Vec<(f64, f64)> {
    let half = len / 2;
    let mut pre = vec![(0.0f64, 0.0f64); z.len() + 1];
    for (i, v) in z.iter().enumerate() {
        pre[i + 1] = (pre[i].0 + v.0, pre[i].1 + v.1);
    }
    (0..z.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(z.len()));
            let n = (b - a) as f64;
            ((pre[b].0 - pre[a].0) / n, (pre[b].1 - pre[a].1) / n)
        })
        .collect()
}

fn quantile(z: &[(f64, f64)], q: f32) -> Option<f64> {
    if z.is_empty() {
        return None;
    }
    let mut m: Vec<f64> = z.iter().map(|&v| mag(v)).collect();
    let at = ((m.len() as f32 * q) as usize).min(m.len() - 1);
    m.select_nth_unstable_by(at, f64::total_cmp);
    (m[at] > 0.0).then_some(m[at])
}

/// Marks as (start, end) in fractional samples: where the phasor's size
/// crosses half the keyed level.
fn find_marks(phasor: &[(f64, f64)], level: f64, shortest: usize) -> Vec<(f64, f64)> {
    let half = level * 0.5;
    let size: Vec<f64> = phasor.iter().map(|&z| mag(z)).collect();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    for (n, &v) in size.iter().enumerate() {
        match (start, v > half) {
            (None, true) => start = Some(n),
            (Some(s), false) => {
                runs.push((s, n));
                start = None;
            }
            _ => {}
        }
    }
    // A mark still on at either end of the audio has no edge there: it is
    // painted on to the end, and gives no edge to measure.
    if let Some(s) = start {
        runs.push((s, size.len()));
    }
    // Join marks split by a short dip, then drop short blips.
    let mut joined: Vec<(usize, usize)> = Vec::new();
    for r in runs {
        match joined.last_mut() {
            Some(last) if r.0 - last.1 < shortest => last.1 = r.1,
            _ => joined.push(r),
        }
    }
    joined.retain(|r| r.1 - r.0 >= shortest);
    let cross = |n: usize| -> f64 {
        // Between samples n-1 and n.
        let (a, b) = (size[n - 1], size[n]);
        if (b - a).abs() < 1e-12 {
            n as f64
        } else {
            (n - 1) as f64 + ((half - a) / (b - a)).clamp(0.0, 1.0)
        }
    };
    let edge = |n: usize| -> f64 {
        if n == 0 {
            f64::NEG_INFINITY
        } else if n >= size.len() {
            f64::INFINITY
        } else {
            cross(n)
        }
    };
    joined.iter().map(|&(s, e)| (edge(s), edge(e))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{render_audio, Station};

    fn in_500(db: f32) -> f32 {
        db - 10.0 * (4_000.0f32 / 500.0).log10()
    }

    /// Power near `freq` over the whole clip.
    fn power_at(samples: &[f32], freq: f32) -> f64 {
        let omega = std::f64::consts::TAU * f64::from(freq) / 8_000.0;
        let z = boxcar(&mix(samples, omega, 1), 81);
        z.iter().map(|&v| mag(v).powi(2)).sum::<f64>() / z.len() as f64
    }

    #[test]
    fn a_square_keyed_carrier_and_its_splatter_come_out() {
        let mut loud = Station::new("CQ TEST K1ABC K1ABC TEST", 700.0, 26.0, in_500(40.0));
        loud.hard = true;
        loud.seed = 3;
        let audio = render_audio(&[loud], 8_000, 8.0, 0.02, 11);
        let cleaned = cancel_carrier(&audio, 8_000, 703.0, &[]).expect("cancelled");
        // The carrier, and its splatter 150 Hz away, are 20 dB down or more.
        for f in [700.0, 850.0, 550.0] {
            let ratio = power_at(&cleaned, f) / power_at(&audio, f);
            assert!(ratio < 0.01, "{f} Hz: {ratio}");
        }
    }

    #[test]
    fn a_shaped_carrier_comes_out_too() {
        let mut loud = Station::new("CQ TEST K1ABC K1ABC TEST", 700.0, 22.0, in_500(35.0));
        loud.seed = 4;
        let mut weak = Station::new("CQ VE3AMXJ VE3AMXJ TEST", 550.0, 20.0, in_500(15.0));
        weak.seed = 9;
        let audio = render_audio(&[loud, weak], 8_000, 8.0, 0.02, 12);
        let cleaned = cancel_carrier(&audio, 8_000, 698.0, &[]).expect("cancelled");
        let ratio = power_at(&cleaned, 700.0) / power_at(&audio, 700.0);
        assert!(ratio < 0.01, "{ratio}");
        // The weak station beside it stays.
        let kept = power_at(&cleaned, 550.0) / power_at(&audio, 550.0);
        assert!(kept > 0.1, "{kept}");
    }

    #[test]
    fn noise_is_left_alone() {
        let audio = render_audio(&[], 8_000, 4.0, 0.02, 13);
        assert!(cancel_carrier(&audio, 8_000, 700.0, &[]).is_none());
    }
}
