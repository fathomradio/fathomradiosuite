//! Wideband search for keyed carriers.
//!
//! A CW signal is a narrow peak whose power keeps crossing a threshold at a
//! typing rate. Steady carriers and flat noise fail that test, so Fathom
//! does not open a decoder on them.

use fathom_dsp::{Complex32, Fft, Window};

/// A periodic Hann window of `n` samples, the analysis window of every FFT here.
pub(crate) fn hann_window(n: usize) -> Vec<f32> {
    let mut window = vec![0.0; n];
    Window::Hann.periodic(&mut window);
    window
}

/// The FFT plan for `n` samples. `n` comes from `choose_fft_size`, a power of two.
pub(crate) fn fft_plan(n: usize) -> Fft {
    Fft::new(n).expect("FFT sizes are powers of two")
}

#[derive(Clone, Debug)]
pub struct Stft {
    pub sample_rate: u32,
    pub fft_size: usize,
    pub hop: usize,
    pub bin_hz: f32,
    /// One magnitude spectrum per hop. Real input stores `fft_size/2+1` bins.
    /// Complex input stores `fft_size` bins in natural FFT order.
    pub frames: Vec<Vec<f32>>,
    pub complex: bool,
}

#[derive(Clone, Debug)]
pub struct Detection {
    pub frequency_hz: f32,
    pub score: f32,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct Spectrogram {
    pub sample_rate: u32,
    pub hop: usize,
    pub bins: usize,
    pub bin_hz: f32,
    /// Lowest frequency represented by display bin 0.
    pub freq_min_hz: f32,
    /// dBFS of byte 0 and byte 255: a full-scale tone reads 0.
    pub db_min: f32,
    pub db_max: f32,
    /// Time-major, `bins` samples per column, 0 = dark, 255 = loud.
    pub columns: Vec<u8>,
    pub column_count: usize,
}

#[must_use]
pub fn choose_fft_size(sample_rate: u32) -> usize {
    let target = (sample_rate as usize / 10).clamp(512, 8192);
    let pow = target.next_power_of_two();
    pow.clamp(512, 8192)
}

#[must_use]
pub fn stft_real(samples: &[f32], sample_rate: u32) -> Stft {
    let fft_size = choose_fft_size(sample_rate);
    let hop = (fft_size / 4).max(64);
    let count = if samples.len() >= fft_size {
        (samples.len() - fft_size) / hop + 1
    } else {
        0
    };
    let window = hann_window(fft_size);
    let plan = fft_plan(fft_size);
    // Frames are independent, so they are worked out on the decoder threads.
    let frames = crate::workers::each_with(
        count,
        || vec![Complex32::default(); fft_size],
        |data, f| {
            let start = f * hop;
            for (k, slot) in data.iter_mut().enumerate() {
                *slot = Complex32::new(samples[start + k] * window[k], 0.0);
            }
            plan.forward(data);
            data[..=fft_size / 2]
                .iter()
                .map(|bin| bin.norm_sqr().sqrt())
                .collect::<Vec<f32>>()
        },
    );
    Stft {
        sample_rate,
        fft_size,
        hop,
        bin_hz: sample_rate as f32 / fft_size as f32,
        frames,
        complex: false,
    }
}

#[must_use]
pub fn stft_iq(i: &[f32], q: &[f32], sample_rate: u32) -> Stft {
    let fft_size = choose_fft_size(sample_rate);
    let hop = (fft_size / 4).max(64);
    let n = i.len().min(q.len());
    let count = if n >= fft_size {
        (n - fft_size) / hop + 1
    } else {
        0
    };
    let window = hann_window(fft_size);
    let plan = fft_plan(fft_size);
    let frames = crate::workers::each_with(
        count,
        || vec![Complex32::default(); fft_size],
        |data, f| {
            let start = f * hop;
            for (k, slot) in data.iter_mut().enumerate() {
                *slot = Complex32::new(i[start + k] * window[k], q[start + k] * window[k]);
            }
            plan.forward(data);
            data.iter()
                .map(|bin| bin.norm_sqr().sqrt())
                .collect::<Vec<f32>>()
        },
    );
    Stft {
        sample_rate,
        fft_size,
        hop,
        bin_hz: sample_rate as f32 / fft_size as f32,
        frames,
        complex: true,
    }
}

#[must_use]
pub fn detect_signals(stft: &Stft, sensitivity: f32) -> Vec<Detection> {
    if stft.frames.len() < 6 {
        return Vec::new();
    }
    let frames = &stft.frames;
    // Static crashes and AGC pumping move every bin of the passband up and
    // down together. A carrier is only taken as keyed when it still keys
    // measured against the passband's level in the same frame.
    let level = band_level(stft);
    let mut column = Vec::with_capacity(frames.len());
    let bins = frames[0].len();
    let seconds = frames.len() as f32 * stft.hop as f32 / stft.sample_rate as f32;
    let sensitivity = sensitivity.clamp(0.4, 3.0);
    let contrast_need = 3.1 / sensitivity;
    let noise_need = 2.2 / sensitivity.sqrt();

    // Each bin is measured on its own, so bins are spread over the decoder threads.
    let per_bin = crate::workers::each_with(
        bins,
        || Vec::with_capacity(frames.len()),
        |col: &mut Vec<f32>, k| {
            col.clear();
            col.extend(frames.iter().map(|f| f[k]));
            col.sort_unstable_by(f32::total_cmp);
            let p50 = col[col.len() / 2];
            let p90 = col[(col.len() * 9) / 10];
            let mid = p50 + 0.45 * (p90 - p50);
            let mut on = 0usize;
            let mut prev = frames[0][k] > mid;
            let mut flips = 0u32;
            for frame in frames {
                let a = frame[k] > mid;
                if a {
                    on += 1;
                }
                if a != prev {
                    flips += 1;
                    prev = a;
                }
            }
            (p50, p90, on as f32 / frames.len() as f32, flips)
        },
    );
    let p50: Vec<f32> = per_bin.iter().map(|b| b.0).collect();
    let p90: Vec<f32> = per_bin.iter().map(|b| b.1).collect();
    let duty: Vec<f32> = per_bin.iter().map(|b| b.2).collect();
    let trans: Vec<u32> = per_bin.iter().map(|b| b.3).collect();

    let floor_vals: Vec<f32> = p50
        .iter()
        .enumerate()
        .filter(|(k, _)| !skip_bin(*k, bins, stft))
        .map(|(_, v)| *v)
        .collect();
    let noise = noise_floor(floor_vals);
    let local = local_floor(&p50, stft, noise);
    let around = level.as_ref().map(|_| local_floor(&p90, stft, noise));

    // A 100 ms FFT window swallows a dit, so keyed CW often looks like a
    // steady peak. Prominence above the noise floor finds those carriers.
    // The symbol decoder, not this scan, decides whether the peak is Morse.
    let _ = (duty, trans, seconds, contrast_need);
    let mut found = Vec::new();
    for k in 1..bins - 1 {
        if skip_bin(k, bins, stft) {
            continue;
        }
        if p90[k] < p90[k - 1] || p90[k] <= p90[k + 1] {
            continue;
        }
        if p90[k] < local[k] * noise_need {
            continue;
        }
        let prominence = p90[k] / noise;
        let keyed = if p50[k] > 0.0 {
            p90[k] / p50[k]
        } else {
            prominence
        };
        if keyed < NOISE_KEYED && p90[k] < local[k] * STEADY_OVER_LOCAL {
            continue;
        }
        let stands_out = around
            .as_ref()
            .is_some_and(|around| p90[k] >= around[k] * OVER_NEIGHBOURS);
        if let Some((scale, typical)) = level.as_ref().filter(|_| !stands_out) {
            let typical = *typical;
            column.clear();
            column.extend(frames.iter().zip(scale).map(|(f, s)| f[k] * s));
            column.sort_unstable_by(f32::total_cmp);
            let lp50 = column[column.len() / 2];
            let lp90 = column[(column.len() * 9) / 10];
            let lkeyed = if lp50 > 0.0 { lp90 / lp50 } else { keyed };
            if lkeyed < NOISE_KEYED && lp90 < local[k] * STEADY_OVER_LOCAL {
                continue;
            }
            // A loud carrier's own keying splatter moves the passband's
            // level with it, so only bins near that level are tested.
            if lp90 < typical * NEAR_BAND_LEVEL && keys_with_band(frames, k, scale) {
                continue;
            }
        }
        if shifts_tone(stft, k, p50[k], p90[k]) {
            continue;
        }
        let freq = interp_freq(k, &p90, stft);
        let score = prominence * keyed.max(1.0);
        found.push(Detection {
            frequency_hz: freq,
            score,
        });
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    // One physical carrier, followed across the passband. A key click or a
    // harmonic lights up other bins with the same on/off pattern. Those are
    // not a second station. Two fists a few tens of hertz apart key
    // differently, so both stay.
    let mut kept: Vec<Detection> = Vec::new();
    let mut kept_act: Vec<Vec<f32>> = Vec::new();
    let mut keyed: Vec<Keyed> = Vec::new();
    for det in found.iter().cloned() {
        let act = track_activity(stft, det.frequency_hz);
        let ghost = kept
            .iter()
            .zip(&kept_act)
            .any(|(other, other_act)| weaker_keying_image(other, &det, other_act, &act))
            || kept
                .iter()
                .any(|strong| keying_sideband(strong, &det, &p90, stft, noise))
            || made_by_others(det.frequency_hz, &act, &keyed, stft);
        if ghost {
            continue;
        }
        keyed.push(Keyed::new(det.frequency_hz, act.clone()));
        kept.push(det);
        kept_act.push(act);
    }
    kept
}

/// For each frame, the factor that brings the passband's level in that
/// frame back to its typical level, and that typical level. `None` when
/// the level holds steady over the buffer.
///
/// The level is the lower quartile of the bins that carry receiver noise,
/// so carriers, which only ever lift bins, hardly move it. Static crashes, impulse noise and a
/// receiver's AGC lift or drop all of those bins at once. Without this a
/// burst of them lifts every bin's 90th percentile together and each bin
/// reads as a keyed carrier.
fn band_level(stft: &Stft) -> Option<(Vec<f32>, f32)> {
    let frames = &stft.frames;
    let bins = frames.first()?.len();
    let mut mean = vec![0.0f32; bins];
    for frame in frames {
        for (m, v) in mean.iter_mut().zip(frame) {
            *m += *v;
        }
    }
    let used: Vec<usize> = (0..bins).filter(|&k| !skip_bin(k, bins, stft)).collect();
    let carry = passband_bins(&mean, used);
    if carry.len() < MIN_LEVEL_BINS {
        return None;
    }
    let mut scratch = Vec::with_capacity(carry.len());
    let level: Vec<f32> = frames
        .iter()
        .map(|frame| {
            scratch.clear();
            scratch.extend(carry.iter().map(|&k| frame[k]));
            let low = scratch.len() / 4;
            *scratch.select_nth_unstable_by(low, f32::total_cmp).1
        })
        .collect();
    let mut sorted = level.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let typical = sorted[sorted.len() / 2];
    let low = sorted[sorted.len() / 10];
    let high = sorted[(sorted.len() * 9) / 10];
    if typical <= 0.0 || low <= 0.0 || high / low < LEVEL_SWING {
        return None;
    }
    let scale = level
        .iter()
        .map(|&l| typical / l.max(typical * 1e-3))
        .collect();
    Some((scale, typical))
}

/// Whether bin `k` rises and falls with the whole passband: a crash, or the
/// AGC recovering from one. Bins where levelling against the passband does
/// not fully cancel the swing are caught by this. A carrier keys on its
/// own, so its level hardly follows the passband's.
fn keys_with_band(frames: &[Vec<f32>], k: usize, scale: &[f32]) -> bool {
    let n = frames.len() as f64;
    let (mut sx, mut sy, mut sxx, mut syy, mut sxy) = (0.0f64, 0.0, 0.0, 0.0, 0.0);
    for (frame, &s) in frames.iter().zip(scale) {
        let x = f64::from(frame[k].max(1e-12)).ln();
        // The passband's own level is the inverse of its levelling factor.
        let y = -f64::from(s.max(1e-12)).ln();
        sx += x;
        sy += y;
        sxx += x * x;
        syy += y * y;
        sxy += x * y;
    }
    let vx = sxx - sx * sx / n;
    let vy = syy - sy * sy / n;
    if vx <= 0.0 || vy <= 0.0 {
        return false;
    }
    let r = (sxy - sx * sy / n) / (vx * vy).sqrt();
    r >= f64::from(FOLLOWS_BAND)
}

/// A crash or an AGC change lifts neighbouring bins alike. A bin whose 90th
/// percentile is this many times its neighbours' (20 dB) is a carrier by
/// itself and is not measured against the passband. Audio that is silent
/// between the keyed elements has no receiver noise to measure against: its
/// passband level is the carrier's own splatter, and levelling against it
/// would cancel the carrier.
const OVER_NEIGHBOURS: f32 = 10.0;
/// Only a bin whose levelled 90th percentile stays under this many times
/// the passband's typical level (20 dB) is tested against the passband.
/// Noise reaches about three times it; a carrier loud enough to move the
/// passband with its own splatter stands far higher.
const NEAR_BAND_LEVEL: f32 = 10.0;
/// Correlation between a bin's level and the passband's, frame by frame,
/// at which the bin is taken as keyed by the band rather than by a sender.
const FOLLOWS_BAND: f32 = 0.5;

/// The bins among `used` that carry the receiver's passband: the louder
/// group when the spectrum splits into two groups at least 20 dB apart (a
/// filter narrower than the audio band), then those within 6 dB of that
/// group's median, so the filter's skirts and its stop band are left out.
/// The stop band holds the sound card's own noise, which no crash or AGC
/// change moves.
fn passband_bins(mean: &[f32], used: Vec<usize>) -> Vec<usize> {
    let mut order = used;
    order.sort_unstable_by(|&a, &b| mean[a].total_cmp(&mean[b]));
    let logs: Vec<f64> = order
        .iter()
        .map(|&k| f64::from(mean[k].max(1e-12)).log10())
        .collect();
    let n = logs.len();
    if n < 2 {
        return order;
    }
    let total: f64 = logs.iter().sum();
    let mut below = 0.0;
    let mut best = (0.0, 0usize);
    for split in 1..n {
        below += logs[split - 1];
        let m0 = below / split as f64;
        let m1 = (total - below) / (n - split) as f64;
        let w0 = split as f64 / n as f64;
        let between = w0 * (1.0 - w0) * (m1 - m0) * (m1 - m0);
        if between > best.0 {
            best = (between, split);
        }
    }
    let split = best.1;
    let mut group = &order[..];
    if split > 0 {
        let m0 = logs[..split].iter().sum::<f64>() / split as f64;
        let m1 = logs[split..].iter().sum::<f64>() / (n - split) as f64;
        if m1 - m0 >= 1.0 {
            group = &order[split..];
        }
    }
    let typical = mean[group[group.len() / 2]];
    group
        .iter()
        .copied()
        .filter(|&k| mean[k] >= typical * IN_PASSBAND)
        .collect()
}

/// A passband bin's mean is at least this fraction of the passband's
/// median (6 dB down in power).
const IN_PASSBAND: f32 = 0.5;
/// Fewer bins than this are too few for a level that carriers cannot move.
const MIN_LEVEL_BINS: usize = 24;
/// The passband's level swings by at least this much (90th over 10th
/// percentile of frames) before bins are measured against it. Steady
/// noise moves it by a few percent and a band full of keyed carriers by
/// about a third; crashes and AGC swings move it several times over.
const LEVEL_SWING: f32 = 2.0;

/// Whether bin `k` is one tone of a frequency-shift keyed signal rather than
/// a keyed carrier.
///
/// A keyed carrier is silent when its key is up. A shift-keyed signal moves
/// its tone instead: while this bin is quiet, another bin a few tens of
/// hertz away carries the tone, and it goes quiet when this one sounds. A
/// second CW station that close keys on its own, as often while this bin
/// sounds as while it is quiet.
fn shifts_tone(stft: &Stft, k: usize, p50: f32, p90: f32) -> bool {
    let bins = stft.frames[0].len();
    let near = ((FSK_NEAR_HZ / stft.bin_hz).ceil() as usize).max(2);
    let reach = ((FSK_REACH_HZ / stft.bin_hz).round() as usize).max(near + 1);
    let mid = p50 + 0.45 * (p90 - p50);
    let (mut quiet, mut quiet_filled, mut sounding, mut sounding_filled) = (0u32, 0u32, 0u32, 0u32);
    for frame in &stft.frames {
        let other = (near..=reach)
            .flat_map(|d| [k.checked_sub(d), Some(k + d)])
            .flatten()
            .filter(|&j| j < bins && !skip_bin(j, bins, stft))
            .any(|j| frame[j] > mid);
        if frame[k] > mid {
            sounding += 1;
            sounding_filled += u32::from(other);
        } else {
            quiet += 1;
            quiet_filled += u32::from(other);
        }
    }
    if quiet == 0 || sounding == 0 {
        return false;
    }
    let filled_quiet = quiet_filled as f32 / quiet as f32;
    let filled_sounding = sounding_filled as f32 / sounding as f32;
    filled_quiet >= FSK_FILLED && filled_quiet - filled_sounding >= FSK_TRADE
}

/// Tones of one shift-keyed signal are looked for this far from a bin,
/// past the bin's own window lobe.
const FSK_NEAR_HZ: f32 = 10.0;
const FSK_REACH_HZ: f32 = 60.0;
/// Share of a bin's quiet frames in which a tone sounds beside it.
const FSK_FILLED: f32 = 0.5;
/// How much more often the tone sounds beside the bin while the bin is
/// quiet than while it sounds.
const FSK_TRADE: f32 = 0.3;

/// Noise level around each bin: the median of the bin medians within
/// [`LOCAL_FLOOR_HZ`], and never below the passband's floor.
///
/// A receiver filter is not flat. Its skirts, and a passband that fills most
/// of the audio band, pull the passband-wide floor below the noise in the
/// middle of the filter, and then every noise bin there looks like a carrier.
/// A keyed carrier spends most of its time key-up, so its own median stays
/// at the noise beside it, and a few carriers in the neighbourhood do not
/// move a median of several dozen bins.
fn local_floor(p50: &[f32], stft: &Stft, noise: f32) -> Vec<f32> {
    let bins = p50.len();
    let reach = (LOCAL_FLOOR_HZ / stft.bin_hz).round().max(12.0) as usize;
    // The carrier's own main lobe is left out of its floor.
    let own = (OWN_LOBE_HZ / stft.bin_hz).ceil().max(2.0) as usize;
    let mut out = vec![noise; bins];
    let mut near = Vec::with_capacity(2 * reach + 1);
    for (k, slot) in out.iter_mut().enumerate() {
        if skip_bin(k, bins, stft) {
            continue;
        }
        near.clear();
        let lo = k.saturating_sub(reach);
        let hi = (k + reach).min(bins - 1);
        near.extend(
            (lo..=hi)
                .filter(|&j| j.abs_diff(k) > own && !skip_bin(j, bins, stft))
                .map(|j| p50[j]),
        );
        if near.len() < reach {
            continue;
        }
        near.sort_unstable_by(f32::total_cmp);
        *slot = near[near.len() / 2].max(noise);
    }
    out
}

/// A bin of plain noise has a 90th percentile about 1.8 times its median.
/// A keyed carrier is far over its own median when the key is down.
const NOISE_KEYED: f32 = 2.1;
/// A bin that does not key is still a carrier when it stands this far over
/// the noise around it (a steady carrier, or one keyed most of the time).
const STEADY_OVER_LOCAL: f32 = 4.0;

/// Half-width of the neighbourhood [`local_floor`] takes its median over.
const LOCAL_FLOOR_HZ: f32 = 150.0;
/// Half-width of a carrier's own peak, left out of its local floor.
const OWN_LOBE_HZ: f32 = 20.0;

/// Typical noise level per bin, from each bin's median magnitude.
///
/// A receiver's audio is band-limited: a 48 kHz sound card carrying a 2.4 kHz
/// SSB or 500 Hz CW filter is mostly empty spectrum. The median over every bin
/// is then the empty part, the floor collapses toward zero, and key-click
/// sidebands and window sidelobes all look like stations. When there is a
/// clearly emptier region, only the bins that carry receiver noise count.
pub(crate) fn noise_floor(mut vals: Vec<f32>) -> f32 {
    if vals.is_empty() {
        return 1e-6;
    }
    vals.sort_unstable_by(f32::total_cmp);
    let all = vals[vals.len() / 2].max(1e-8);
    // Split the bins into an empty and an occupied group on a log scale
    // (Otsu's method). Only a wide gap between the two means the audio was
    // filtered; plain noise across the whole band has no such gap.
    let logs: Vec<f64> = vals
        .iter()
        .map(|v| f64::from(v.max(1e-12)).log10())
        .collect();
    let n = logs.len();
    let total: f64 = logs.iter().sum();
    let mut below = 0.0;
    let mut best = (0.0, 0usize);
    for split in 1..n {
        below += logs[split - 1];
        let w0 = split as f64 / n as f64;
        let w1 = 1.0 - w0;
        let m0 = below / split as f64;
        let m1 = (total - below) / (n - split) as f64;
        let between = w0 * w1 * (m1 - m0) * (m1 - m0);
        if between > best.0 {
            best = (between, split);
        }
    }
    let split = best.1;
    if split == 0 {
        return all;
    }
    let m0 = logs[..split].iter().sum::<f64>() / split as f64;
    let m1 = logs[split..].iter().sum::<f64>() / (n - split) as f64;
    let occupied = &vals[split..];
    // A receiver's passband carries flat noise: its bins' medians sit within
    // a few dB of each other. A very loud carrier's keying splatter also
    // makes a wide group 20 dB over the floor, but one that falls away from
    // the carrier, so its spread is wide. Taking that as the floor hid every
    // weak station within a few hundred hertz of a +40 dB one.
    let q = |f: f64| f64::from(occupied[((occupied.len() - 1) as f64 * f) as usize]).log10();
    let flat = q(0.75) - q(0.25) < 0.35;
    // 20 dB between the groups, and enough occupied bins to be a passband
    // rather than a handful of carriers.
    if m1 - m0 >= 1.0 && flat && occupied.len() >= (n / 100).max(8) && occupied.len() * 2 < n {
        occupied[occupied.len() / 2].max(1e-8)
    } else {
        all
    }
}

/// Follow the loudest bin within a few tens of hertz so a drifting carrier
/// stays one track. The series is the magnitude of that track, one hop at a time.
fn track_activity(stft: &Stft, freq_hz: f32) -> Vec<f32> {
    let mut expect = freq_hz;
    let mut series = Vec::with_capacity(stft.frames.len());
    let reach = (40.0 / stft.bin_hz).round().clamp(2.0, 8.0) as usize;
    for frame in &stft.frames {
        let center = bin_of(expect, stft);
        let lo = center.saturating_sub(reach).max(1);
        let hi = (center + reach).min(frame.len().saturating_sub(2));
        let mut best_k = center.clamp(lo, hi);
        let mut best = 0.0f32;
        for (k, &value) in frame.iter().enumerate().take(hi + 1).skip(lo) {
            if value > best {
                best = value;
                best_k = k;
            }
        }
        series.push(best);
        let tracked = bin_center(best_k as f32, stft);
        if (tracked - freq_hz).abs() < 80.0 {
            expect = expect * 0.75 + tracked * 0.25;
        }
    }
    series
}

fn bin_of(freq_hz: f32, stft: &Stft) -> usize {
    let bin = if stft.complex {
        let n = stft.fft_size as f32;
        let wrapped = freq_hz / stft.bin_hz;
        if wrapped < 0.0 {
            wrapped + n
        } else {
            wrapped
        }
    } else {
        freq_hz / stft.bin_hz
    };
    let max = stft
        .frames
        .first()
        .map(|f| f.len().saturating_sub(1))
        .unwrap_or(0);
    (bin.round() as usize).clamp(0, max)
}

/// A peak this far over the noise floor (p90 against the median) is a
/// carrier in its own right, not the floor's own spread.
const CLEAR_OF_NOISE: f32 = 6.0;

/// Hard keying puts sidebands on both sides of a strong carrier, at the same
/// distance and about the same level. A weak peak whose mirror image across a
/// much stronger carrier is just as loud is one of those sidebands, not a
/// station. A real weak station has no twin at exactly the mirror frequency.
fn keying_sideband(
    strong: &Detection,
    weak: &Detection,
    p90: &[f32],
    stft: &Stft,
    noise: f32,
) -> bool {
    let ratio = weak.score / strong.score.max(1e-6);
    let df = (weak.frequency_hz - strong.frequency_hz).abs();
    if ratio >= 0.05 || !(100.0..600.0).contains(&df) {
        return false;
    }
    let level = |freq: f32| {
        let center = bin_of(freq, stft);
        let lo = center.saturating_sub(2);
        let hi = (center + 2).min(p90.len().saturating_sub(1));
        p90[lo..=hi].iter().copied().fold(0.0f32, f32::max)
    };
    let here = level(weak.frequency_hz);
    let mirror_hz = 2.0 * strong.frequency_hz - weak.frequency_hz;
    let mirror = level(mirror_hz);
    if here <= 0.0 || !(0.5..2.0).contains(&(mirror / here)) {
        return false;
    }
    // Sidebands key together. Two weak stations either side of a loud one,
    // the same distance out, are two fists that do not. Only for clear
    // carriers: near the floor both sides are mostly noise and the
    // correlation says nothing.
    if here < CLEAR_OF_NOISE * noise || mirror < CLEAR_OF_NOISE * noise {
        return true;
    }
    let act = track_activity(stft, weak.frequency_hz);
    let twin = track_activity(stft, mirror_hz);
    activity_correlation(&act, &twin) >= 0.25
}

/// A much weaker peak beside a carrier, or a tiny image of it, is splatter.
fn weaker_keying_image(
    strong: &Detection,
    weak: &Detection,
    strong_act: &[f32],
    weak_act: &[f32],
) -> bool {
    let ratio = weak.score / strong.score.max(1e-6);
    let df = (strong.frequency_hz - weak.frequency_hz).abs();
    // Closer than this, two peaks are one carrier split across FFT bins. No
    // decoder could pull two stations that close apart anyway.
    if df < 20.0 {
        return true;
    }
    // A second station this loud is not a click, whatever its offset.
    if ratio > 0.5 {
        return false;
    }
    // One peak straddling two bins.
    if df < 28.0 {
        return true;
    }
    // A fist of its own: its keying does not follow the carrier's at all.
    // Splatter, clicks and sidelobes are only there while the carrier keys.
    // A 10 dB station beside a 50 dB one is far weaker than any splatter
    // limit below, and it is still a station.
    let corr = activity_correlation(strong_act, weak_act);
    if corr < 0.2 {
        return false;
    }
    // Key clicks and window sidelobes sit beside the carrier, well down.
    if df < 180.0 && ratio < 0.2 {
        return true;
    }
    // Wider splatter is quieter. A real fist 400 Hz away is louder than this.
    if df < 560.0 && ratio < 0.008 {
        return true;
    }
    // Distant harmonics of a clean tone are far below any station we can copy.
    if ratio < 0.0008 {
        return true;
    }
    // Same on/off pattern when the magnitudes really do follow the carrier.
    ratio < 0.35 && corr >= 0.80
}

/// A carrier this much weaker than another one (25 dB) can be made by it.
const PRODUCT_LEVEL: f32 = 0.056;
/// Seconds that the loud carrier has to be silent for before its silence says
/// anything about the weak one.
const PRODUCT_SILENCE_SEC: f32 = 1.5;
/// Share of the loud carrier's keying that its product sounds in, and how much
/// less often, as a fraction of that, it may sound in the silence.
const PRODUCT_WITH: f32 = 0.5;
const PRODUCT_WITHOUT: f32 = 0.2;
/// Pauses of the loud carrier to look at. A station beside it may well pause
/// in one of them too.
const PRODUCT_PAUSES: u32 = 3;
/// Distance of a mixing product from where two carriers put it, in hertz.
const PRODUCT_HZ: f32 = 8.0;

/// A carrier's level frame by frame.
pub(crate) struct Keyed {
    frequency_hz: f32,
    level: f32,
    act: Vec<f32>,
}

impl Keyed {
    fn new(frequency_hz: f32, act: Vec<f32>) -> Self {
        Self {
            frequency_hz,
            level: keyed_level(&act),
            act,
        }
    }

    pub(crate) fn at(stft: &Stft, frequency_hz: f32) -> Self {
        Self::new(frequency_hz, track_activity(stft, frequency_hz))
    }

    /// Whether it sounds in frame `k`. None on an edge.
    fn sounds(&self, k: usize) -> Option<bool> {
        match self.act.get(k)? {
            v if *v > self.level * 0.5 => Some(true),
            v if *v < self.level * 0.05 => Some(false),
            _ => None,
        }
    }
}

fn keyed_level(act: &[f32]) -> f32 {
    let mut sorted = act.to_vec();
    if sorted.is_empty() {
        return 0.0;
    }
    let at = sorted.len() * 9 / 10;
    *sorted.select_nth_unstable_by(at, f32::total_cmp).1
}

/// The carrier at `frequency_hz` of `stft` sounds whenever a much louder one
/// does and never without it. It is splatter of that one's keying, or what an
/// overloaded receiver makes of two stations, which sounds only while both of
/// them send. A station of its own also keys in the other's pauses.
pub(crate) fn rides_on_others(stft: &Stft, frequency_hz: f32, others: &[Keyed]) -> bool {
    made_by_others(
        frequency_hz,
        &track_activity(stft, frequency_hz),
        others,
        stft,
    )
}

fn made_by_others(frequency_hz: f32, act: &[f32], others: &[Keyed], stft: &Stft) -> bool {
    let own = keyed_level(act);
    let loud: Vec<&Keyed> = others
        .iter()
        .filter(|k| own <= k.level * PRODUCT_LEVEL)
        .collect();
    let least = PRODUCT_SILENCE_SEC * stft.sample_rate as f32 / stft.hop as f32;
    let follows = |keyed: &dyn Fn(usize) -> Option<bool>, least: f32| {
        let (mut with, mut on, mut without, mut off) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let (mut pauses, mut paused) = (0, false);
        for (k, v) in act.iter().enumerate() {
            let heard = f32::from(u8::from(*v > own * 0.35));
            let state = keyed(k);
            pauses += u32::from(state == Some(false) && !paused);
            paused = state == Some(false) || (paused && state.is_none());
            match state {
                Some(true) => (with, on) = (with + heard, on + 1.0),
                Some(false) => (without, off) = (without + heard, off + 1.0),
                None => {}
            }
        }
        off >= least
            && on > 0.0
            && pauses >= PRODUCT_PAUSES
            && with >= on * PRODUCT_WITH
            && without / off <= PRODUCT_WITHOUT * with / on
    };
    // An overtone is where it has to be, so less silence will do.
    let overtone = |a: &Keyed| {
        [2.0, 3.0]
            .iter()
            .any(|n| (n * a.frequency_hz - frequency_hz).abs() <= PRODUCT_HZ)
    };
    if loud.iter().any(|a| {
        let least = if overtone(a) { least / 3.0 } else { least };
        follows(&|k| a.sounds(k), least)
    }) {
        return true;
    }
    loud.iter().enumerate().any(|(n, a)| {
        loud.iter().enumerate().any(|(m, b)| {
            let (f, g) = (a.frequency_hz, b.frequency_hz);
            n != m
                && [2.0 * f - g, f + g, f - g]
                    .iter()
                    .any(|hz| (hz - frequency_hz).abs() <= PRODUCT_HZ)
                && follows(
                    &|k| match (a.sounds(k), b.sounds(k)) {
                        (Some(true), Some(true)) => Some(true),
                        (Some(false), _) | (_, Some(false)) => Some(false),
                        _ => None,
                    },
                    least,
                )
        })
    })
}

fn activity_correlation(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    if n < 8 {
        return 0.0;
    }
    let n_f = n as f32;
    let mean_a = a.iter().take(n).sum::<f32>() / n_f;
    let mean_b = b.iter().take(n).sum::<f32>() / n_f;
    let mut num = 0.0f32;
    let mut da = 0.0f32;
    let mut db = 0.0f32;
    for (x, y) in a.iter().take(n).zip(b.iter().take(n)) {
        let dx = x - mean_a;
        let dy = y - mean_b;
        num += dx * dy;
        da += dx * dx;
        db += dy * dy;
    }
    if da < 1e-12 || db < 1e-12 {
        return 0.0;
    }
    num / (da * db).sqrt()
}

fn skip_bin(k: usize, bins: usize, stft: &Stft) -> bool {
    let freq = bin_center(k as f32, stft);
    if stft.complex {
        let nyq = stft.sample_rate as f32 / 2.0;
        freq.abs() < 150.0 || freq.abs() > nyq * 0.96
    } else {
        freq < 250.0 || freq > stft.sample_rate as f32 * 0.48 || k + 1 >= bins
    }
}

fn bin_center(bin: f32, stft: &Stft) -> f32 {
    if stft.complex {
        let n = stft.fft_size as f32;
        let wrapped = if bin > n / 2.0 { bin - n } else { bin };
        wrapped * stft.bin_hz
    } else {
        bin * stft.bin_hz
    }
}

fn interp_freq(k: usize, p90: &[f32], stft: &Stft) -> f32 {
    let left = p90[k - 1];
    let mid = p90[k];
    let right = p90[k + 1];
    let denom = left - 2.0 * mid + right;
    let delta = if denom.abs() < 1e-9 {
        0.0
    } else {
        (0.5 * (left - right) / denom).clamp(-0.5, 0.5)
    };
    bin_center(k as f32 + delta, stft)
}

#[must_use]
pub fn spectrogram(stft: &Stft) -> Spectrogram {
    let (bins, bin_hz, freq_min) = display_layout(stft.sample_rate, stft.complex);
    let mut columns = Vec::with_capacity(stft.frames.len() * bins);
    let mut mags = Vec::new();
    let mut raw_columns: Vec<Vec<f32>> = Vec::with_capacity(stft.frames.len());
    for frame in &stft.frames {
        let col = aggregate_frame(frame, stft, bins, bin_hz, freq_min);
        mags.extend_from_slice(&col);
        raw_columns.push(col);
    }
    // Scale to the noise inside the receiver's passband, not the empty
    // spectrum a filtered recording leaves around it.
    let noise = if mags.is_empty() {
        -80.0
    } else {
        mag_db(noise_floor(mags))
    };
    let db_min = noise - 6.0;
    let db_max = noise + 42.0;
    for col in &raw_columns {
        for &mag in col {
            columns.push(scale_db(mag_db(mag), db_min, db_max));
        }
    }
    // Hann peak gain, so the reported range is in dBFS.
    let full_scale = mag_db(stft.fft_size as f32 / if stft.complex { 2.0 } else { 4.0 });
    Spectrogram {
        sample_rate: stft.sample_rate,
        hop: stft.hop,
        bins,
        bin_hz,
        freq_min_hz: freq_min,
        db_min: db_min - full_scale,
        db_max: db_max - full_scale,
        column_count: raw_columns.len(),
        columns,
    }
}

#[must_use]
pub fn display_layout(sample_rate: u32, complex: bool) -> (usize, f32, f32) {
    let span = if complex {
        sample_rate as f32
    } else {
        sample_rate as f32 / 2.0
    };
    let bins = ((span / 12.0).round() as usize).clamp(160, 640);
    let bin_hz = span / bins as f32;
    let freq_min = if complex {
        -(sample_rate as f32) / 2.0
    } else {
        0.0
    };
    (bins, bin_hz, freq_min)
}

pub(crate) fn aggregate_frame(
    frame: &[f32],
    stft: &Stft,
    bins: usize,
    bin_hz: f32,
    freq_min: f32,
) -> Vec<f32> {
    let mut col = vec![0.0f32; bins];
    for (k, &mag) in frame.iter().enumerate() {
        let freq = bin_center(k as f32, stft);
        let idx = ((freq - freq_min) / bin_hz).floor() as isize;
        if idx >= 0 && (idx as usize) < bins {
            let slot = &mut col[idx as usize];
            if mag > *slot {
                *slot = mag;
            }
        }
    }
    col
}

#[must_use]
pub fn mag_db(mag: f32) -> f32 {
    20.0 * mag.max(1e-12).log10()
}

#[must_use]
pub fn scale_db(db: f32, db_min: f32, db_max: f32) -> u8 {
    let t = ((db - db_min) / (db_max - db_min).max(1.0)).clamp(0.0, 1.0);
    (t * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{render_audio, Station};

    /// Second-order sections in cascade: high-pass at `low`, low-pass at
    /// `high`, the shape a receiver's filter gives its audio.
    fn receiver_filter(audio: &mut [f32], rate: f32, low: f32, high: f32) {
        let section = |audio: &mut [f32], hz: f32, high_pass: bool| {
            let w = std::f32::consts::TAU * hz / rate;
            let (c, alpha) = (w.cos(), w.sin() / std::f32::consts::SQRT_2);
            let b = if high_pass {
                [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0]
            } else {
                [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0]
            };
            let a = [1.0 + alpha, -2.0 * c, 1.0 - alpha];
            let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
            for s in audio.iter_mut() {
                let y = (b[0] * *s + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2) / a[0];
                (x2, x1, y2, y1) = (x1, *s, y1, y);
                *s = y;
            }
        };
        for _ in 0..3 {
            section(audio, low, true);
            section(audio, high, false);
        }
    }

    #[test]
    fn noise_through_a_wide_filter_is_not_a_carrier() {
        // A 2.1 kHz filter fills more than half of 8 kHz audio.
        let mut audio = render_audio(&[], 8_000, 12.0, 0.05, 9);
        receiver_filter(&mut audio, 8_000.0, 200.0, 2_300.0);
        let found = detect_signals(&stft_real(&audio, 8_000), 1.0);
        assert!(
            found.len() <= 1,
            "{} noise carriers: {found:?}",
            found.len()
        );
    }

    #[test]
    fn a_keyed_carrier_in_a_wide_filter_is_found() {
        let text = "CQ TEST K1ABC K1ABC TEST ".repeat(3);
        let station = Station::new(text.trim(), 1_100.0, 26.0, 0.0);
        let mut audio = render_audio(&[station], 8_000, 12.0, 0.05, 9);
        receiver_filter(&mut audio, 8_000.0, 200.0, 2_300.0);
        let found = detect_signals(&stft_real(&audio, 8_000), 1.0);
        assert!(
            found
                .iter()
                .any(|d| (d.frequency_hz - 1_100.0).abs() < 15.0),
            "{found:?}"
        );
    }

    #[test]
    fn finds_two_tones() {
        let stations = vec![
            Station::new("CQ CQ DE W1AMXY W1AMXY K", 700.0, 20.0, 20.0),
            Station::new("CQ DX DE N7AXZR N7AXZR K", 1400.0, 18.0, 16.0),
        ];
        let audio = render_audio(&stations, 8_000, 8.0, 0.02, 7);
        let stft = stft_real(&audio, 8_000);
        let found = detect_signals(&stft, 1.0);
        assert!(
            found.iter().any(|d| (d.frequency_hz - 700.0).abs() < 20.0),
            "missing 700: {found:?}"
        );
        assert!(
            found.iter().any(|d| (d.frequency_hz - 1400.0).abs() < 20.0),
            "missing 1400: {found:?}"
        );
    }

    #[test]
    fn a_keyed_tone_and_its_images_are_one_carrier() {
        let audio = render_audio(&crate::generate::key_click_images(), 8_000, 8.0, 0.01, 9);
        let found = detect_signals(&stft_real(&audio, 8_000), 1.0);
        assert_eq!(
            found.len(),
            1,
            "images of one carrier: {:?}",
            found
                .iter()
                .map(|d| format!("{:.0} Hz", d.frequency_hz))
                .collect::<Vec<_>>()
        );
        assert!((found[0].frequency_hz - 750.0).abs() < 15.0);
    }

    #[test]
    fn two_fists_seventy_hertz_apart_both_stay() {
        let stations = vec![
            Station::new("CQ TEST DE W1AMXY W1AMXY", 1000.0, 24.0, 18.0),
            Station::new("CQ TEST DE K8AXLR K8AXLR", 1070.0, 28.0, 18.0),
        ];
        let audio = render_audio(&stations, 8_000, 8.0, 0.02, 11);
        let found = detect_signals(&stft_real(&audio, 8_000), 1.0);
        assert!(
            found.iter().any(|d| (d.frequency_hz - 1000.0).abs() < 25.0),
            "lost 1000: {found:?}"
        );
        assert!(
            found.iter().any(|d| (d.frequency_hz - 1070.0).abs() < 25.0),
            "lost 1070: {found:?}"
        );
    }

    fn strong_band(extra: Option<Station>, rate: u32) -> Vec<f32> {
        // A loud, hard-keyed 36 WPM machine next to a 30 WPM paddle. On a
        // 48 kHz sound card the machine's keying sidebands, about 200 Hz either
        // side, must not come out as extra copies of the same station.
        let mut fast = Station::new(
            "CQ DE K6AXSS K6AXSS K CQ DE K6AXSS K6AXSS K",
            2720.0,
            36.0,
            16.0,
        );
        fast.seed = 25;
        let mut other = Station::new(
            "CQ TEST DE K8AXLR K8AXLR CQ TEST DE K8AXLR",
            2240.0,
            30.0,
            16.0,
        );
        other.seed = 24;
        other.fist = crate::generate::Fist::Paddle;
        let mut stations = vec![fast, other];
        stations.extend(extra);
        render_audio(&stations, rate, 12.0, 0.02, 0xC0FFEE)
    }

    fn freqs(found: &[Detection]) -> Vec<String> {
        found
            .iter()
            .map(|d| format!("{:.0} Hz", d.frequency_hz))
            .collect()
    }

    #[test]
    fn keying_sidebands_of_a_loud_station_are_not_stations() {
        for rate in [8_000, 44_100, 48_000] {
            let audio = strong_band(None, rate);
            let found = detect_signals(&stft_real(&audio, rate), 1.0);
            assert_eq!(found.len(), 2, "{rate} Hz: {:?}", freqs(&found));
        }
    }

    #[test]
    fn a_weak_station_beside_a_loud_one_is_kept() {
        // Same distance as a sideband, but alone on that side: a real station.
        let mut weak = Station::new("CQ DE W8IXAA W8IXAA K", 2930.0, 18.0, 4.0);
        weak.seed = 26;
        let audio = strong_band(Some(weak), 48_000);
        let found = detect_signals(&stft_real(&audio, 48_000), 1.0);
        assert!(
            found.iter().any(|d| (d.frequency_hz - 2930.0).abs() < 15.0),
            "weak station lost: {:?}",
            freqs(&found)
        );
    }

    /// What a sound card hands over from a receiver: audio band-limited to
    /// 4 kHz, sampled at 48 kHz, so most of the spectrum is empty.
    fn band_limited_48k(audio_8k: &[f32]) -> Vec<f32> {
        let up = 6usize;
        let half = 32i64;
        (0..audio_8k.len() * up)
            .map(|j| {
                let t = j as f64 / up as f64;
                let c = t.floor() as i64;
                let mut acc = 0.0;
                for k in (c - half + 1)..=(c + half) {
                    if k < 0 || k as usize >= audio_8k.len() {
                        continue;
                    }
                    let x = t - k as f64;
                    let sinc = if x.abs() < 1e-9 {
                        1.0
                    } else {
                        (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                    };
                    let w = 0.5 + 0.5 * (std::f64::consts::PI * x / half as f64).cos();
                    acc += f64::from(audio_8k[k as usize]) * sinc * w;
                }
                acc as f32
            })
            .collect()
    }

    #[test]
    fn band_limited_receiver_audio_finds_each_station_once() {
        let audio = band_limited_48k(&strong_band(None, 8_000));
        let found = detect_signals(&stft_real(&audio, 48_000), 1.0);
        assert_eq!(found.len(), 2, "{:?}", freqs(&found));
    }
}
