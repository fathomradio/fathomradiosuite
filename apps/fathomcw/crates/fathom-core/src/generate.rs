//! Synthetic CW recordings for tests and the in-app demo band.
//!
//! SNR is full-band: `10 log10( (A^2 / 2) / noise_rms^2 )`, where `A` is the
//! peak tone amplitude while the key is down and `noise_rms` is the RMS of
//! white noise across the whole Nyquist band. A narrow decoder then sees a
//! higher in-band SNR.

use crate::morse::{dit_seconds, encode_morse};

/// Peak absolute sample after the final normalize of [`render_audio`].
pub const MIX_PEAK: f32 = 0.89;

/// How the elements were timed. Each carrier in a passband can use a different fist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fist {
    /// Perfect 1:3:7 PARIS timing.
    Machine,
    /// Electronic keyer: stable dits and dahs, human letter and word spacing.
    Paddle,
    /// Straight key: heavy, uneven elements and spacing, with a slow speed drift.
    Straight,
}

#[derive(Clone, Debug)]
pub struct Station {
    pub text: String,
    pub freq_hz: f32,
    pub wpm: f32,
    /// Full-band SNR of this station, in dB, before the mix is normalized.
    pub snr_db: f32,
    pub start_sec: f32,
    /// Fractional timing jitter, 0 for machine-sent. 0.2 is a rough fist.
    pub jitter: f32,
    /// Slow fading frequency. 0 disables QSB.
    pub qsb_hz: f32,
    /// Depth 0..1. 0.7 dips the carrier to 30% amplitude.
    pub qsb_depth: f32,
    /// Where in its cycle the fade starts, in radians. 0 starts at the
    /// middle of the swing, heading up.
    pub qsb_phase: f32,
    pub seed: u64,
    pub fist: Fist,
    /// Scale on the gaps between letters and words. 1 is the fist's own
    /// spacing; 0.6 runs letters and words together, as a hurried sender does.
    pub spacing: f32,
    /// Frequency change from the start of the buffer to the end, in hertz.
    pub chirp_hz: f32,
    /// Broadband burst on each key edge.
    pub clicks: bool,
    /// Square keying with no rise time: the splatter of a rig with no
    /// keying shaping, sinc sidebands hundreds of hertz wide.
    pub hard: bool,
}

impl Station {
    #[must_use]
    pub fn new(text: impl Into<String>, freq_hz: f32, wpm: f32, snr_db: f32) -> Self {
        Self {
            text: text.into(),
            freq_hz,
            wpm,
            snr_db,
            start_sec: 0.15,
            jitter: 0.0,
            qsb_hz: 0.0,
            qsb_depth: 0.0,
            qsb_phase: 0.0,
            seed: 1,
            fist: Fist::Machine,
            spacing: 1.0,
            chirp_hz: 0.0,
            clicks: false,
            hard: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExpectedStation {
    pub text: String,
    pub freq_hz: f32,
    pub wpm: f32,
    pub callsign: String,
    pub fist: Fist,
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn u32(&mut self) -> u32 {
        // SplitMix64, low 32 bits. Deterministic on every platform we ship.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) as u32
    }

    fn uniform(&mut self) -> f32 {
        self.u32() as f32 / u32::MAX as f32
    }

    fn gaussian(&mut self) -> f32 {
        let u1 = self.uniform().clamp(1e-7, 1.0);
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()
    }

    fn signed(&mut self) -> f32 {
        self.uniform() * 2.0 - 1.0
    }
}

/// Render real audio. Noise is shared; each station's amplitude is set from its SNR
/// against `noise_rms`, then the whole mix (signal and noise) is scaled so the
/// peak is [`MIX_PEAK`]. That scale keeps the requested SNRs.
#[must_use]
pub fn render_audio(
    stations: &[Station],
    sample_rate: u32,
    seconds: f32,
    noise_rms: f32,
    noise_seed: u64,
) -> Vec<f32> {
    let n = (seconds * sample_rate as f32).round().max(1.0) as usize;
    let mut signal = vec![0.0f32; n];
    for station in stations {
        mix_station(&mut signal, station, sample_rate, noise_rms);
    }
    let mut noise = vec![0.0f32; n];
    let mut rng = Rng::new(noise_seed);
    for s in &mut noise {
        *s = rng.gaussian() * noise_rms;
    }
    normalize_pair(&mut signal, &mut noise);
    for (s, nse) in signal.iter_mut().zip(noise) {
        *s += nse;
    }
    signal
}

/// Complex baseband. `freq_hz` on each station is the offset from the center frequency.
#[must_use]
pub fn render_iq(
    stations: &[Station],
    sample_rate: u32,
    seconds: f32,
    noise_rms: f32,
    noise_seed: u64,
) -> (Vec<f32>, Vec<f32>) {
    let n = (seconds * sample_rate as f32).round().max(1.0) as usize;
    let mut i_sig = vec![0.0f32; n];
    let mut q_sig = vec![0.0f32; n];
    for station in stations {
        mix_station_iq(&mut i_sig, &mut q_sig, station, sample_rate, noise_rms);
    }
    let mut i_n = vec![0.0f32; n];
    let mut q_n = vec![0.0f32; n];
    let mut rng = Rng::new(noise_seed);
    for k in 0..n {
        // Split the noise power equally between I and Q so the complex noise
        // power matches `noise_rms^2` (each rail gets rms/sqrt(2)).
        let scale = noise_rms / std::f32::consts::SQRT_2;
        i_n[k] = rng.gaussian() * scale;
        q_n[k] = rng.gaussian() * scale;
    }
    let peak = peak_complex(&i_sig, &q_sig).max(1e-6);
    let gain = MIX_PEAK / peak;
    for k in 0..n {
        i_sig[k] = i_sig[k] * gain + i_n[k] * gain;
        q_sig[k] = q_sig[k] * gain + q_n[k] * gain;
    }
    (i_sig, q_sig)
}

fn normalize_pair(signal: &mut [f32], noise: &mut [f32]) {
    let peak = signal.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    let gain = MIX_PEAK / peak;
    for s in signal.iter_mut() {
        *s *= gain;
    }
    for s in noise.iter_mut() {
        *s *= gain;
    }
}

fn peak_complex(i: &[f32], q: &[f32]) -> f32 {
    i.iter()
        .zip(q)
        .fold(0.0f32, |m, (a, b)| m.max((a * a + b * b).sqrt()))
}

fn mix_station(buf: &mut [f32], station: &Station, sr: u32, noise_rms: f32) {
    let env = keying_envelope(buf.len(), sr, station);
    let amp = amplitude_for_snr(station.snr_db, noise_rms);
    let mut phase = 0.0f32;
    let mut rng = Rng::new(station.seed.wrapping_add(9));
    let n = buf.len().max(1) as f32;
    for (i, (sample, &e)) in buf.iter_mut().zip(env.iter()).enumerate() {
        let freq = station.freq_hz + station.chirp_hz * (i as f32 / n);
        let dphi = std::f32::consts::TAU * freq / sr as f32;
        *sample += e * amp * phase.cos();
        if station.clicks && i > 0 {
            let edge = (e - env[i - 1]).abs();
            if edge > 0.25 {
                *sample += edge * amp * 3.0 * rng.gaussian();
            }
        }
        phase = (phase + dphi) % std::f32::consts::TAU;
    }
}

/// Short loud bursts, the static crashes a noise blanker is meant to ignore.
pub fn add_qrn(buf: &mut [f32], sample_rate: u32, crashes_per_sec: f32, seed: u64) {
    if crashes_per_sec <= 0.0 || buf.is_empty() {
        return;
    }
    let mut rng = Rng::new(seed);
    let gap = (sample_rate as f32 / crashes_per_sec).max(1.0);
    let mut at = (gap * 0.3) as usize;
    while at < buf.len() {
        let width = ((0.001 + 0.002 * rng.uniform()) * sample_rate as f32) as usize;
        let width = width.clamp(1, 64);
        let amp = 0.35 + 0.5 * rng.uniform();
        for i in 0..width {
            if at + i < buf.len() {
                buf[at + i] += rng.gaussian() * amp;
            }
        }
        at += (gap * (0.55 + rng.uniform())) as usize;
    }
}

fn mix_station_iq(
    i_buf: &mut [f32],
    q_buf: &mut [f32],
    station: &Station,
    sr: u32,
    noise_rms: f32,
) {
    let env = keying_envelope(i_buf.len(), sr, station);
    let amp = amplitude_for_snr(station.snr_db, noise_rms);
    let mut phase = 0.0f32;
    let n = i_buf.len().max(1) as f32;
    for k in 0..i_buf.len() {
        let freq = station.freq_hz + station.chirp_hz * (k as f32 / n);
        let dphi = std::f32::consts::TAU * freq / sr as f32;
        let e = env[k] * amp;
        i_buf[k] += e * phase.cos();
        q_buf[k] += e * phase.sin();
        phase = (phase + dphi) % std::f32::consts::TAU;
    }
}

fn amplitude_for_snr(snr_db: f32, noise_rms: f32) -> f32 {
    noise_rms * (2.0 * 10f32.powf(snr_db / 10.0)).sqrt()
}

/// Raised-cosine keyed envelope, 0..1, including QSB.
fn keying_envelope(n: usize, sr: u32, station: &Station) -> Vec<f32> {
    let mut env = vec![0.0f32; n];
    let sr_f = sr as f32;
    let mut rng = Rng::new(station.seed);
    let mut t = station.start_sec.max(0.0);
    let morse = encode_morse(&station.text);
    // Fast fists need a shorter rise so a 24 ms dit still has a flat top.
    let nominal = dit_seconds(station.wpm).max(0.008);
    let rise = if station.hard {
        1
    } else {
        (nominal * 0.12 * sr_f).round().clamp(1.0, 0.006 * sr_f) as usize
    };

    let tokens: Vec<&str> = morse.split(' ').filter(|tok| !tok.is_empty()).collect();
    for (i, token) in tokens.iter().enumerate() {
        if *token == "/" {
            continue;
        }
        let symbols: Vec<char> = token.chars().collect();
        for (s, sym) in symbols.iter().enumerate() {
            let dur = mark_seconds(station, t, *sym == '-', &mut rng);
            paint_mark(&mut env, sr, t, dur, rise);
            t += dur;
            if s + 1 != symbols.len() {
                t += gap_seconds(station, t, GapKind::Element, &mut rng);
            }
        }
        let next_word = tokens.get(i + 1).copied() == Some("/");
        let kind = if next_word {
            GapKind::Word
        } else {
            GapKind::Letter
        };
        // Never closer than an element gap, or two letters would merge.
        let dit = clock(station, t);
        t += (gap_seconds(station, t, kind, &mut rng) * station.spacing).max(dit);
    }

    if station.qsb_hz > 0.0 && station.qsb_depth > 0.0 {
        let depth = station.qsb_depth.clamp(0.0, 0.95);
        for (i, sample) in env.iter_mut().enumerate() {
            let time = i as f32 / sr_f;
            let fade = 1.0
                - depth
                    * 0.5
                    * (1.0
                        - (std::f32::consts::TAU * station.qsb_hz * time + station.qsb_phase)
                            .sin());
            *sample *= fade;
        }
    }
    env
}

enum GapKind {
    Element,
    Letter,
    Word,
}

fn clock(station: &Station, t: f32) -> f32 {
    let base = dit_seconds(station.wpm).max(0.008);
    let wander = match station.fist {
        Fist::Machine => 0.0,
        Fist::Paddle => 0.035 * (std::f32::consts::TAU * 0.08 * t).sin(),
        Fist::Straight => 0.12 * (std::f32::consts::TAU * 0.06 * t).sin(),
    };
    base * (1.0 + wander)
}

fn mark_seconds(station: &Station, t: f32, dah: bool, rng: &mut Rng) -> f32 {
    let dit = clock(station, t);
    let jitter = station.jitter.clamp(0.0, 0.4);
    match station.fist {
        Fist::Machine => {
            let units = if dah { 3.0 } else { 1.0 };
            dit * units * (1.0 + jitter * rng.signed())
        }
        Fist::Paddle => {
            // Keyer holds the element clock. The hand only chooses dit or dah.
            let wobble = 1.0 + (0.06 + jitter) * rng.signed();
            if dah {
                dit * 3.0 * (1.0 + 0.04 * rng.signed())
            } else {
                dit * wobble
            }
        }
        Fist::Straight => {
            // Heavy, inconsistent weight. Dahs are not a fixed 3:1.
            if dah {
                dit * (2.45 + 1.15 * rng.uniform())
            } else {
                dit * (0.82 + 0.48 * rng.uniform())
            }
        }
    }
    .max(dit * 0.4)
}

fn gap_seconds(station: &Station, t: f32, kind: GapKind, rng: &mut Rng) -> f32 {
    let dit = clock(station, t);
    match (station.fist, kind) {
        (Fist::Machine, GapKind::Element) => dit,
        (Fist::Machine, GapKind::Letter) => 3.0 * dit,
        (Fist::Machine, GapKind::Word) => 7.0 * dit,
        (Fist::Paddle, GapKind::Element) => dit * (0.88 + 0.24 * rng.uniform()),
        (Fist::Paddle, GapKind::Letter) => dit * (2.5 + 1.5 * rng.uniform()),
        (Fist::Paddle, GapKind::Word) => dit * (5.6 + 2.4 * rng.uniform()),
        (Fist::Straight, GapKind::Element) => dit * (0.55 + 0.7 * rng.uniform()),
        (Fist::Straight, GapKind::Letter) => dit * (2.6 + 1.8 * rng.uniform()),
        (Fist::Straight, GapKind::Word) => dit * (5.4 + 2.8 * rng.uniform()),
    }
}

fn paint_mark(env: &mut [f32], sr: u32, start: f32, dur: f32, rise: usize) {
    let sr_f = sr as f32;
    let i0 = (start * sr_f).round().max(0.0) as usize;
    let len = (dur * sr_f).round().max(1.0) as usize;
    for k in 0..len {
        let idx = i0 + k;
        if idx >= env.len() {
            break;
        }
        let edge = edge_gain(k, len, rise);
        env[idx] = env[idx].max(edge);
    }
}

fn edge_gain(k: usize, len: usize, rise: usize) -> f32 {
    let rise = rise.min(len / 2).max(1);
    let shaped = if k < rise {
        let x = k as f32 / rise as f32;
        0.5 - 0.5 * (std::f32::consts::PI * x).cos()
    } else if k + rise >= len {
        let x = (len - 1 - k) as f32 / rise as f32;
        0.5 - 0.5 * (std::f32::consts::PI * x).cos()
    } else {
        1.0
    };
    shaped.clamp(0.0, 1.0)
}

/// One machine-sent carrier and quieter copies of the same fist.
///
/// The copies sit where key clicks and tone harmonics show up. They are not
/// other stations: same text, same seed, lower level.
#[must_use]
pub fn key_click_images() -> Vec<Station> {
    let text = "CQ DE W1AMXY W1AMXY K";
    let mut stations = Vec::new();
    for (df, snr) in [
        (0.0, 36.0),
        (-106.0, 18.0),
        (106.0, 18.0),
        (-224.0, 12.0),
        (240.0, 12.0),
        (272.0, 8.0),
        (500.0, 4.0),
        (1000.0, -2.0),
        (1500.0, -4.0),
        (2250.0, -6.0),
    ] {
        let mut station = Station::new(text, 750.0 + df, 20.0, snr);
        station.seed = 9;
        station.start_sec = 0.2;
        stations.push(station);
    }
    stations
}

/// A full receiver passband: machine, paddle, and straight-key stations at
/// once, from a slow 12 WPM fist up to 48 WPM. The callsign is the station
/// actually sending (`DE <call>`).
#[must_use]
pub fn demo_recording() -> (Vec<f32>, u32, Vec<ExpectedStation>) {
    demo_recording_with_snr(1.0)
}

/// `snr_offset_db` is added to every station. Negative values make the band harder.
#[must_use]
pub fn demo_recording_with_snr(snr_offset_db: f32) -> (Vec<f32>, u32, Vec<ExpectedStation>) {
    let stations = demo_stations(snr_offset_db);
    let expected = stations
        .iter()
        .map(|s| ExpectedStation {
            text: s.text.clone(),
            freq_hz: s.freq_hz,
            wpm: s.wpm,
            callsign: extract_expected_call(&s.text),
            fist: s.fist,
        })
        .collect();
    // Long enough for a 12 WPM straight-key exchange to finish while the
    // faster stations are still in the same passband.
    let audio = render_audio(&stations, 8_000, 20.0, 0.02, 0xC0FFEE);
    (audio, 8_000, expected)
}

fn extract_expected_call(text: &str) -> String {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for pair in tokens.windows(2) {
        if pair[0].eq_ignore_ascii_case("DE") {
            return pair[1].to_ascii_uppercase();
        }
    }
    tokens.last().copied().unwrap_or("").to_ascii_uppercase()
}

#[must_use]
pub fn demo_stations(snr_offset_db: f32) -> Vec<Station> {
    vec![
        station(
            "CQ DE W8IXAA W8IXAA K",
            430.0,
            12.0,
            16.0 + snr_offset_db,
            Fist::Straight,
            21,
            0.0,
        ),
        station(
            "CQ DX DE N7AXZR N7AXZR K",
            880.0,
            18.0,
            15.0 + snr_offset_db,
            Fist::Paddle,
            22,
            0.0,
        ),
        station(
            "CQ CQ DE W1AMXY W1AMXY K",
            1340.0,
            22.0,
            18.0 + snr_offset_db,
            Fist::Machine,
            23,
            0.0,
        ),
        station(
            "K1AMXT DE N7AMQX 599 K",
            1780.0,
            27.0,
            14.0 + snr_offset_db,
            Fist::Paddle,
            24,
            0.25,
        ),
        station(
            "CQ TEST DE K8AXLR K8AXLR",
            2240.0,
            35.0,
            15.0 + snr_offset_db,
            Fist::Straight,
            25,
            0.0,
        ),
        station(
            "CQ DE K6AXSS K6AXSS K",
            2720.0,
            48.0,
            16.0 + snr_offset_db,
            Fist::Machine,
            26,
            0.0,
        ),
    ]
}

fn station(
    text: &str,
    freq_hz: f32,
    wpm: f32,
    snr_db: f32,
    fist: Fist,
    seed: u64,
    qsb_hz: f32,
) -> Station {
    Station {
        text: text.into(),
        freq_hz,
        wpm,
        snr_db,
        start_sec: 0.2,
        jitter: 0.0,
        qsb_hz,
        qsb_depth: if qsb_hz > 0.0 { 0.4 } else { 0.0 },
        qsb_phase: 0.0,
        seed,
        fist,
        spacing: 1.0,
        chirp_hz: 0.0,
        clicks: false,
        hard: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dit_length_matches_wpm() {
        let station = Station::new("E", 700.0, 20.0, 40.0);
        let env = keying_envelope(8_000, 8_000, &station);
        let marks = env.iter().filter(|s| **s > 0.5).count();
        // 20 WPM dit is 60 ms = 480 samples, plus raised-cosine edges still above 0.5 for most of it.
        assert!((marks as i32 - 480).abs() < 80, "marks {marks}");
    }
}
