// SPDX-License-Identifier: GPL-2.0-or-later

//! End-to-end tests of the transmitter and receiver.

use std::f64::consts::TAU;

use fathommodem_dsp::{Complex32, Fft, Window};
use fathommodem_fec::{BlockSize, Rate};

use crate::tx::{frame_len, PaprControl};
use crate::{
    FrameHeader, FrameType, Modulation, Profile, ProfileId, Receiver, RxFrame, Transmitter,
};

/// Small deterministic generator for test bits and noise.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn bit(&mut self) -> bool {
        self.next() >> 63 == 1
    }

    fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    fn gauss(&mut self) -> f64 {
        let r = (-2.0 * self.uniform().ln()).sqrt();
        r * (TAU * self.uniform()).cos()
    }
}

fn header(modulation: Modulation, blocks: u8, sequence: u8) -> FrameHeader {
    FrameHeader {
        version: crate::header::VERSION,
        frame_type: FrameType::ArqData,
        profile: ProfileId::Wide2300,
        modulation,
        rate: Some(Rate::R1_2),
        block_size: BlockSize::Short,
        blocks,
        sequence,
        redundancy: 0,
    }
}

fn payload(rng: &mut Rng, header: &FrameHeader) -> Vec<bool> {
    (0..header.payload_bits()).map(|_| rng.bit()).collect()
}

/// Add white noise for an SNR in dB measured in 3000 Hz, against the
/// mean power of `signal_power`.
fn add_noise(audio: &mut [f32], signal_power: f64, snr_db: f64, rng: &mut Rng) {
    let noise_power = signal_power / 10f64.powf(snr_db / 10.0) * (4000.0 / 3000.0);
    let sigma = noise_power.sqrt();
    for x in audio.iter_mut() {
        *x += (sigma * rng.gauss()) as f32;
    }
}

/// Shift real audio by `offset_hz` through its analytic signal, computed
/// with one large FFT.
fn shift(audio: &[f32], offset_hz: f64) -> Vec<f32> {
    let n = audio.len().next_power_of_two();
    let fft = Fft::new(n).unwrap();
    let mut buf: Vec<Complex32> = audio.iter().map(|&x| Complex32::new(x, 0.0)).collect();
    buf.resize(n, Complex32::ZERO);
    fft.forward(&mut buf);
    for (k, x) in buf.iter_mut().enumerate() {
        if k == 0 || k == n / 2 {
            continue;
        }
        *x = if k < n / 2 {
            x.scale(2.0)
        } else {
            Complex32::ZERO
        };
    }
    fft.inverse(&mut buf);
    buf.iter()
        .take(audio.len())
        .enumerate()
        .map(|(t, z)| {
            let angle = TAU * offset_hz * t as f64 / 8000.0;
            (*z * Complex32::new(angle.cos() as f32, angle.sin() as f32)).re
        })
        .collect()
}

fn mean_power(x: &[f32]) -> f64 {
    x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64
}

fn receive(audio: &[f32]) -> Vec<RxFrame> {
    let mut rx = Receiver::new(Profile::WIDE_2300);
    let mut frames = Vec::new();
    rx.push(audio, &mut frames);
    frames
}

fn errors(frame: &RxFrame, bits: &[bool]) -> usize {
    frame
        .llrs
        .iter()
        .zip(bits)
        .filter(|(l, &b)| (**l < 0.0) != b)
        .count()
        + bits.len().saturating_sub(frame.llrs.len())
}

#[test]
fn clean_loopback_for_every_modulation() {
    let mut rng = Rng(12_345);
    for modulation in Modulation::ALL {
        let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
        let h = header(modulation, 2, 7);
        let bits = payload(&mut rng, &h);
        let mut audio = vec![0.0; 1234];
        tx.modulate(&h, &bits, &mut audio).unwrap();
        audio.extend(std::iter::repeat_n(0.0, 500));
        let frames = receive(&audio);
        assert_eq!(frames.len(), 1, "{modulation:?}");
        assert_eq!(frames[0].header, h);
        assert_eq!(errors(&frames[0], &bits), 0, "{modulation:?}");
        assert!(frames[0].offset_hz.abs() < 0.5);
        assert!(frames[0].snr_db > 25.0, "{}", frames[0].snr_db);
        assert!(
            (frames[0].position as i64 - 1234).abs() < 8,
            "{}",
            frames[0].position
        );
    }
}

#[test]
fn back_to_back_frames_with_noise_and_offset() {
    let mut rng = Rng(777);
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    let mut audio = vec![0.0; 3000];
    let mut sent = Vec::new();
    for seq in 0..3u8 {
        let h = header(Modulation::Qpsk, 3, seq);
        let bits = payload(&mut rng, &h);
        tx.modulate(&h, &bits, &mut audio).unwrap();
        sent.push((h, bits));
    }
    audio.extend(std::iter::repeat_n(0.0, 2000));
    let power = mean_power(&audio[3000..audio.len() - 2000]);
    for offset in [-140.0, -37.0, 0.0, 61.0, 125.0] {
        let mut shifted = shift(&audio, offset);
        add_noise(&mut shifted, power, 15.0, &mut rng);
        let frames = receive(&shifted);
        assert_eq!(frames.len(), 3, "offset {offset}");
        for (frame, (h, bits)) in frames.iter().zip(&sent) {
            assert_eq!(frame.header, *h);
            // The start estimate comes from one symbol; tracking refines it.
            assert!(
                (f64::from(frame.offset_hz) - offset).abs() < 2.0,
                "{offset} {}",
                frame.offset_hz
            );
            assert!(
                (f64::from(frame.end_offset_hz) - offset).abs() < 0.2,
                "{offset} {}",
                frame.end_offset_hz
            );
            let e = errors(frame, bits);
            assert!(e * 1000 < bits.len(), "offset {offset}: {e} errors");
        }
    }
}

#[test]
fn block_size_does_not_change_the_result() {
    let mut rng = Rng(99);
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    let h = header(Modulation::Qam16, 2, 1);
    let bits = payload(&mut rng, &h);
    let mut audio = vec![0.0; 700];
    tx.modulate(&h, &bits, &mut audio).unwrap();
    audio.extend(std::iter::repeat_n(0.0, 300));
    let power = mean_power(&audio);
    add_noise(&mut audio, power, 20.0, &mut rng);
    let whole = receive(&audio);
    let mut rx = Receiver::new(Profile::WIDE_2300);
    let mut parts = Vec::new();
    for chunk in audio.chunks(97) {
        rx.push(chunk, &mut parts);
    }
    assert_eq!(whole.len(), 1);
    assert_eq!(whole, parts);
}

#[test]
fn noise_alone_finds_nothing() {
    let mut rng = Rng(4242);
    let mut audio: Vec<f32> = (0..8000 * 20).map(|_| (0.3 * rng.gauss()) as f32).collect();
    // A steady carrier in the band as well, for the second half.
    for (t, x) in audio.iter_mut().enumerate().skip(8000 * 10) {
        *x += (0.3 * (TAU * 1210.0 * t as f64 / 8000.0).cos()) as f32;
    }
    assert!(receive(&audio).is_empty());
}

#[test]
fn clipping_limits_the_peaks() {
    let mut rng = Rng(5);
    let h = header(Modulation::Qam16, 8, 0);
    let bits = payload(&mut rng, &h);
    let mut plain = Transmitter::new(
        Profile::WIDE_2300,
        PaprControl {
            clip_db: None,
            iterations: 0,
        },
    );
    let mut audio = Vec::new();
    plain.modulate(&h, &bits, &mut audio).unwrap();
    let unclipped = plain.last_papr().papr_db();
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    audio.clear();
    tx.modulate(&h, &bits, &mut audio).unwrap();
    let clipped = tx.last_papr().papr_db();
    assert!(unclipped > 8.5, "{unclipped}");
    assert!(unclipped - clipped > 1.0, "{unclipped} {clipped}");
    assert!(clipped < 8.0, "{clipped}");
    // The audio peak stays well inside full scale.
    let peak = audio.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak < 0.95, "{peak}");
}

/// Width of the band holding 99 % of the power, from an averaged
/// periodogram, and the level outside the occupied band.
fn occupied_bandwidth(audio: &[f32], profile: &Profile, guard_hz: f64) -> (f64, f64) {
    let n = 1024;
    let fft = Fft::new(n).unwrap();
    let mut window = vec![0.0f32; n];
    Window::Hann.periodic(&mut window);
    let mut power = vec![0.0f64; n / 2];
    for chunk in audio.chunks_exact(n / 2).collect::<Vec<_>>().windows(2) {
        let mut buf: Vec<Complex32> = chunk[0]
            .iter()
            .chain(chunk[1])
            .zip(&window)
            .map(|(&x, &w)| Complex32::new(x * w, 0.0))
            .collect();
        fft.forward(&mut buf);
        for (p, z) in power.iter_mut().zip(&buf) {
            *p += f64::from(z.norm_sqr());
        }
    }
    let total: f64 = power.iter().sum();
    let mut low = 0.0;
    let mut lo = 0;
    while low + power[lo] < 0.005 * total {
        low += power[lo];
        lo += 1;
    }
    let mut high = 0.0;
    let mut hi = n / 2 - 1;
    while high + power[hi] < 0.005 * total {
        high += power[hi];
        hi -= 1;
    }
    let bin_hz = 8000.0 / n as f64;
    let width = (hi - lo + 1) as f64 * bin_hz;
    // Peak level beyond 200 Hz outside the nominal band edges, relative
    // to the mean in-band level per bin.
    let centre = f64::from(profile.center_hz);
    let half = f64::from(profile.occupied_bandwidth_hz()) / 2.0;
    let edge_lo = ((centre - half - guard_hz) / bin_hz) as usize;
    let edge_hi = (((centre + half + guard_hz) / bin_hz) as usize).min(n / 2);
    let inner_lo = ((centre - half) / bin_hz) as usize + 2;
    let inner_hi = ((centre + half) / bin_hz) as usize - 2;
    let in_band: f64 = power[inner_lo..inner_hi].iter().sum::<f64>() / (inner_hi - inner_lo) as f64;
    let outside = power[..edge_lo]
        .iter()
        .chain(&power[edge_hi..])
        .fold(0.0f64, |m, &p| m.max(p));
    (width, 10.0 * (outside / in_band).log10())
}

#[test]
fn signal_stays_inside_the_occupied_bandwidth() {
    let mut rng = Rng(31);
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    let mut audio = Vec::new();
    for seq in 0..3 {
        let h = header(Modulation::Qam64, 6, seq);
        let bits = payload(&mut rng, &h);
        tx.modulate(&h, &bits, &mut audio).unwrap();
    }
    let (width, near_db) = occupied_bandwidth(&audio, &Profile::WIDE_2300, 200.0);
    let (_, far_db) = occupied_bandwidth(&audio, &Profile::WIDE_2300, 500.0);
    assert!(width <= 2400.0, "99% bandwidth {width} Hz");
    assert!(width <= f64::from(crate::MAX_OCCUPIED_BANDWIDTH_HZ));
    assert!(
        near_db < -24.0,
        "level 200 Hz outside the band: {near_db} dB"
    );
    assert!(far_db < -40.0, "level 500 Hz outside the band: {far_db} dB");
}

#[test]
fn frame_length_matches_the_audio() {
    let mut rng = Rng(8);
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    let h = header(Modulation::Bpsk, 1, 0);
    let bits = payload(&mut rng, &h);
    let mut audio = Vec::new();
    tx.modulate(&h, &bits, &mut audio).unwrap();
    assert_eq!(audio.len(), frame_len(&h));
    assert!(tx.modulate(&h, &bits[1..], &mut audio).is_err());
}

fn robust(modulation: Modulation, blocks: u8, sequence: u8) -> FrameHeader {
    FrameHeader {
        profile: ProfileId::Robust2300,
        ..header(modulation, blocks, sequence)
    }
}

#[test]
fn one_receiver_hears_both_profiles_that_share_carriers() {
    let mut rng = Rng(4_242);
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    assert!(tx.sends(ProfileId::Robust2300));
    let headers = [
        header(Modulation::Qpsk, 2, 1),
        robust(Modulation::Bpsk, 1, 2),
        header(Modulation::Qam16, 3, 3),
    ];
    let mut audio = vec![0.0; 800];
    let mut sent = Vec::new();
    for h in &headers {
        let bits = payload(&mut rng, h);
        tx.modulate(h, &bits, &mut audio).unwrap();
        audio.extend(std::iter::repeat_n(0.0, 300));
        sent.push(bits);
    }
    let power = mean_power(&audio);
    let mut audio = shift(&audio, 37.0);
    add_noise(&mut audio, power, 20.0, &mut rng);

    let frames = receive(&audio);
    assert_eq!(frames.len(), 3);
    for ((f, h), bits) in frames.iter().zip(&headers).zip(&sent) {
        assert_eq!(f.header, *h);
        assert_eq!(f.llrs.len(), h.payload_bits());
        assert_eq!(errors(f, bits), 0, "{h:?}");
        assert!((f.offset_hz - 37.0).abs() < 1.0, "{}", f.offset_hz);
    }

    // A receiver for one profile alone ignores the other's frames.
    for (profile, expect) in [(Profile::WIDE_2300, 2), (Profile::ROBUST_2300, 1)] {
        let mut rx = Receiver::single(profile);
        assert!(!rx.receives(if profile.id == ProfileId::Wide2300 {
            ProfileId::Robust2300
        } else {
            ProfileId::Wide2300
        }));
        let mut frames = Vec::new();
        rx.push(&audio, &mut frames);
        assert_eq!(frames.len(), expect, "{profile:?}");
        assert!(frames.iter().all(|f| f.header.profile == profile.id));
    }
}

#[test]
fn robust_frames_are_found_where_wide_ones_are_not() {
    // At -6 dB in 3000 Hz, on a plain noisy channel, the 2300 Hz
    // profile's preamble and header are lost almost every time; the
    // robust profile's are found almost every time.
    let mut rng = Rng(9_090);
    let count = 5;
    let mut found = [0usize; 2];
    for (k, make) in [header, robust].into_iter().enumerate() {
        let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
        let mut audio = vec![0.0; 1000];
        let mut on_air = 0.0;
        let mut on_air_len = 0;
        for i in 0..count {
            let h = make(Modulation::Bpsk, 1, i as u8);
            let bits = payload(&mut rng, &h);
            let start = audio.len();
            tx.modulate(&h, &bits, &mut audio).unwrap();
            on_air += mean_power(&audio[start..]) * (audio.len() - start) as f64;
            on_air_len += audio.len() - start;
            audio.extend(std::iter::repeat_n(0.0, 2000));
        }
        add_noise(&mut audio, on_air / on_air_len as f64, -6.0, &mut rng);
        found[k] = receive(&audio)
            .iter()
            .filter(|f| f.header.sequence < count as u8 && f.header.blocks == 1)
            .count();
    }
    assert!(found[0] <= 1, "{found:?}");
    assert!(found[1] >= count - 1, "{found:?}");
}

/// Audio as a receiving sound card whose clock runs `ppm` parts per
/// million fast would take it: sample `m` of the output is the input
/// at time `m / (1 + ppm)`, from a Hann-windowed sinc of 48 taps.
fn resample(audio: &[f32], ppm: f64) -> Vec<f32> {
    const HALF: i64 = 24;
    let ratio = 1.0 + ppm * 1e-6;
    let len = (audio.len() as f64 * ratio) as usize;
    (0..len)
        .map(|m| {
            let t = m as f64 / ratio;
            let centre = t.floor() as i64;
            let mut acc = 0.0;
            for k in centre - HALF + 1..=centre + HALF {
                let Some(&x) = usize::try_from(k).ok().and_then(|k| audio.get(k)) else {
                    continue;
                };
                let d = t - k as f64;
                let sinc = if d.abs() < 1e-9 {
                    1.0
                } else {
                    (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d)
                };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * d / HALF as f64).cos();
                acc += f64::from(x) * sinc * window;
            }
            acc as f32
        })
        .collect()
}

#[test]
fn long_frames_follow_a_sample_clock_offset() {
    let mut rng = Rng(4242);
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    let mut h = header(Modulation::Qam16, 16, 0);
    h.block_size = BlockSize::Long;
    let mut audio = vec![0.0; 2000];
    let mut sent = Vec::new();
    for seq in 0..2u8 {
        h.sequence = seq;
        let bits = payload(&mut rng, &h);
        tx.modulate(&h, &bits, &mut audio).unwrap();
        sent.push(bits);
    }
    audio.extend(std::iter::repeat_n(0.0, 4000));
    // Each frame is over 6 s long: at 400 ppm it ends ten baseband
    // samples away from where its start puts it.
    let seconds = frame_len(&h) as f64 / f64::from(crate::AUDIO_RATE);
    assert!(seconds > 6.0, "{seconds}");
    let power = mean_power(&audio[2000..audio.len() - 4000]);
    for ppm in [-400.0, 400.0] {
        let mut heard = resample(&audio, ppm);
        add_noise(&mut heard, power, 25.0, &mut rng);
        let mut rx = Receiver::new(Profile::WIDE_2300);
        let mut frames = Vec::new();
        for chunk in heard.chunks(160) {
            rx.push(chunk, &mut frames);
        }
        assert_eq!(frames.len(), 2, "{ppm} ppm");
        for (frame, bits) in frames.iter().zip(&sent) {
            let e = errors(frame, bits);
            assert!(e * 1000 < bits.len(), "{ppm} ppm: {e} errors");
            assert!(
                (f64::from(frame.clock_ppm) - ppm).abs() < 10.0,
                "{ppm} ppm measured as {}",
                frame.clock_ppm
            );
        }
        let learned = rx.clock_ppm().expect("learned from the frames");
        assert!((f64::from(learned) - ppm).abs() < 10.0, "{learned}");
    }
}

#[test]
fn block_size_does_not_change_the_result_with_a_clock_offset() {
    let mut rng = Rng(515);
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    let mut audio = vec![0.0; 700];
    for seq in 0..2u8 {
        let h = header(Modulation::Qpsk, 6, seq);
        let bits = payload(&mut rng, &h);
        tx.modulate(&h, &bits, &mut audio).unwrap();
    }
    audio.extend(std::iter::repeat_n(0.0, 1500));
    let power = mean_power(&audio);
    let mut heard = resample(&audio, -250.0);
    add_noise(&mut heard, power, 12.0, &mut rng);
    let whole = receive(&heard);
    let mut rx = Receiver::new(Profile::WIDE_2300);
    let mut parts = Vec::new();
    for chunk in heard.chunks(113) {
        rx.push(chunk, &mut parts);
    }
    assert_eq!(whole.len(), 2);
    assert_eq!(whole, parts);
}

/// Two 64-QAM frames after `lead_in` samples of noise, at 30 dB SNR,
/// under a carrier at `freq` hertz, `level_db` above the signal, keyed
/// on and off every 60 ms when `keyed`. Returns the audio, the headers
/// and the bits sent.
fn under_a_carrier(
    lead_in: usize,
    freq: f64,
    level_db: f64,
    keyed: bool,
) -> (Vec<f32>, Vec<(FrameHeader, Vec<bool>)>) {
    let mut rng = Rng(4242);
    let mut tx = Transmitter::new(Profile::WIDE_2300, PaprControl::default());
    let mut audio = vec![0.0; lead_in];
    let mut sent = Vec::new();
    for seq in 0..2u8 {
        let h = header(Modulation::Qam64, 4, seq);
        let bits = payload(&mut rng, &h);
        tx.modulate(&h, &bits, &mut audio).unwrap();
        sent.push((h, bits));
    }
    audio.extend(std::iter::repeat_n(0.0, 2000));
    let power = mean_power(&audio[lead_in..audio.len() - 2000]);
    add_noise(&mut audio, power, 30.0, &mut rng);
    let amplitude = (2.0 * power * 10f64.powf(level_db / 10.0)).sqrt();
    let element = 480;
    let mut on = true;
    for (t, x) in audio.iter_mut().enumerate() {
        if keyed && t % element == 0 {
            on = rng.bit();
        }
        if on {
            *x += (amplitude * (TAU * freq * t as f64 / 8000.0).cos()) as f32;
        }
    }
    (audio, sent)
}

#[test]
fn notches_remove_a_strong_carrier_between_the_ofdm_carriers() {
    // 20 dB above the whole signal, half way between two OFDM carriers,
    // so without the notch it spreads over the band.
    let (audio, sent) = under_a_carrier(16_000, 1515.0, 20.0, false);
    let frames = receive(&audio);
    assert_eq!(frames.len(), 2);
    for (frame, (h, bits)) in frames.iter().zip(&sent) {
        assert_eq!(frame.header, *h);
        let e = errors(frame, bits);
        assert!(e * 100 < bits.len(), "{e} errors");
    }
    let mut rx = Receiver::new(Profile::WIDE_2300);
    rx.set_notch(false);
    assert!(!rx.notch_enabled());
    let mut without = Vec::new();
    rx.push(&audio, &mut without);
    assert!(without.is_empty(), "{} frames", without.len());
}

#[test]
fn notches_keep_a_keyed_carrier_to_a_few_ofdm_carriers() {
    let (audio, sent) = under_a_carrier(16_000, 1210.0, 10.0, true);
    let frames = receive(&audio);
    assert_eq!(frames.len(), 2);
    for (frame, (h, bits)) in frames.iter().zip(&sent) {
        assert_eq!(frame.header, *h);
        let e = errors(frame, bits);
        assert!(e * 10 < bits.len(), "{e} errors");
    }
}

#[test]
fn block_size_does_not_change_the_result_with_notches() {
    let (audio, _) = under_a_carrier(9_000, 2071.0, 20.0, false);
    let whole = receive(&audio);
    let mut rx = Receiver::new(Profile::WIDE_2300);
    let mut parts = Vec::new();
    for chunk in audio.chunks(131) {
        rx.push(chunk, &mut parts);
    }
    assert_eq!(whole.len(), 2);
    assert_eq!(whole, parts);
}

fn on(profile: ProfileId, modulation: Modulation, blocks: u8, sequence: u8) -> FrameHeader {
    FrameHeader {
        profile,
        ..header(modulation, blocks, sequence)
    }
}

#[test]
fn narrow_and_2800_profiles_loop_back_with_noise_and_offset() {
    let mut rng = Rng(5_005);
    for (profile, offset) in [
        (Profile::NARROW_500, -97.0),
        (Profile::NARROW_500, 140.0),
        (Profile::WIDE_2800, -140.0),
        (Profile::WIDE_2800, 61.0),
    ] {
        let mut tx = Transmitter::new(profile, PaprControl::default());
        let mut audio = vec![0.0; 2100];
        let mut sent = Vec::new();
        for (seq, modulation) in Modulation::ALL.into_iter().enumerate() {
            let h = on(profile.id, modulation, 2, seq as u8);
            let bits = payload(&mut rng, &h);
            tx.modulate(&h, &bits, &mut audio).unwrap();
            sent.push((h, bits));
        }
        audio.extend(std::iter::repeat_n(0.0, 2000));
        let power = mean_power(&audio[2100..audio.len() - 2000]);
        let mut shifted = shift(&audio, offset);
        add_noise(&mut shifted, power, 30.0, &mut rng);
        let mut rx = Receiver::new(profile);
        let mut frames = Vec::new();
        rx.push(&shifted, &mut frames);
        assert_eq!(frames.len(), sent.len(), "{:?} {offset}", profile.id);
        for (frame, (h, bits)) in frames.iter().zip(&sent) {
            assert_eq!(frame.header, *h);
            assert!(
                (f64::from(frame.end_offset_hz) - offset).abs() < 0.2,
                "{:?} {offset} {}",
                profile.id,
                frame.end_offset_hz
            );
            let e = errors(frame, bits);
            assert!(e * 1000 < bits.len(), "{h:?} {offset}: {e} errors");
        }
    }
}

#[test]
fn each_receiver_finds_only_its_own_carriers_frames() {
    // Frames of every profile, one after another. Each receiver reads
    // the frames of the profiles that share its carriers and no others.
    let mut rng = Rng(6_006);
    let mut audio = vec![0.0; 1500];
    let mut sent = Vec::new();
    for (seq, id) in ProfileId::ALL.into_iter().enumerate() {
        let mut tx = Transmitter::new(id.profile(), PaprControl::default());
        let h = on(id, Modulation::Qpsk, 1, seq as u8);
        let bits = payload(&mut rng, &h);
        tx.modulate(&h, &bits, &mut audio).unwrap();
        audio.extend(std::iter::repeat_n(0.0, 900));
        sent.push(h);
    }
    let power = mean_power(&audio);
    add_noise(&mut audio, power, 20.0, &mut rng);
    for id in [
        ProfileId::Wide2300,
        ProfileId::Narrow500,
        ProfileId::Wide2800,
    ] {
        let mut rx = Receiver::new(id.profile());
        let mut frames = Vec::new();
        for chunk in audio.chunks(800) {
            rx.push(chunk, &mut frames);
        }
        let expected: Vec<FrameHeader> = sent
            .iter()
            .filter(|h| rx.receives(h.profile))
            .copied()
            .collect();
        let got: Vec<FrameHeader> = frames.iter().map(|f| f.header).collect();
        assert_eq!(got, expected, "{id:?}");
    }
}

#[test]
fn every_profile_stays_inside_its_band() {
    let mut rng = Rng(7_007);
    for id in [ProfileId::Narrow500, ProfileId::Wide2800] {
        let profile = id.profile();
        let mut tx = Transmitter::new(profile, PaprControl::default());
        let mut audio = Vec::new();
        for seq in 0..3 {
            let h = on(id, Modulation::Qam64, 3, seq);
            let bits = payload(&mut rng, &h);
            tx.modulate(&h, &bits, &mut audio).unwrap();
        }
        let (width, near_db) = occupied_bandwidth(&audio, &profile, 200.0);
        assert!(
            width <= f64::from(profile.occupied_bandwidth_hz()) + 100.0,
            "{id:?} 99% bandwidth {width} Hz"
        );
        assert!(width <= f64::from(crate::MAX_OCCUPIED_BANDWIDTH_HZ));
        assert!(near_db < -24.0, "{id:?} {near_db} dB 200 Hz outside");
    }
}

/// Width between the outermost frequencies whose power is within 26 dB of
/// the middle of the signal, as a spectrum display shows it, and width of
/// the band that holds all but a part 26 dB below the rest. In hertz.
fn widths(audio: &[f32]) -> (f32, f32) {
    const N: usize = 4096;
    let fft = Fft::new(N).unwrap();
    let mut window = vec![0.0; N];
    Window::Hann.periodic(&mut window);
    let mut power = vec![0.0f32; N / 2];
    for block in audio.windows(N).step_by(N / 2) {
        let mut buf: Vec<Complex32> = block
            .iter()
            .zip(&window)
            .map(|(x, w)| Complex32::new(x * w, 0.0))
            .collect();
        fft.forward(&mut buf);
        for (p, x) in power.iter_mut().zip(&buf) {
            *p += x.norm_sqr();
        }
    }
    let hz = crate::AUDIO_RATE as f32 / N as f32;
    let down = 10f32.powf(-2.6);
    let total: f32 = power.iter().sum();

    // The typical level inside the signal is the median of its strong part.
    let mut strong: Vec<f32> = power.clone();
    strong.sort_by(|a, b| b.total_cmp(a));
    let level = strong[(400.0 / hz) as usize / 2];
    let above = |p: &&f32| **p > level * down;
    let first = power.iter().position(|p| above(&p)).unwrap();
    let last = power.iter().rposition(|p| above(&p)).unwrap();

    let side = total * down / (1.0 + down) / 2.0;
    let reach = |powers: &mut dyn Iterator<Item = &f32>| {
        let mut sum = 0.0;
        powers
            .take_while(|p| {
                sum += **p;
                sum < side
            })
            .count()
    };
    let low = reach(&mut power.iter());
    let high = power.len() - reach(&mut power.iter().rev());
    ((last - first) as f32 * hz, (high - low) as f32 * hz)
}

/// 47 CFR 97.3(a)(8) measures bandwidth 26 dB down, and 97.307(f)(3) allows
/// 2.8 kHz on HF. Both readings of "26 dB down" have to fit.
#[test]
fn every_profile_keeps_inside_its_bandwidth() {
    let mut rng = Rng(2_800);
    for (id, display, power) in [
        (ProfileId::Narrow500, 820.0, 620.0),
        (ProfileId::Wide2300, 2680.0, 2320.0),
        (ProfileId::Robust2300, 2680.0, 2320.0),
        (ProfileId::Wide2800, 2800.0, 2700.0),
    ] {
        for modulation in [Modulation::Bpsk, Modulation::Qam64] {
            let h = on(id, modulation, 12, 0);
            let mut tx = Transmitter::new(id.profile(), PaprControl::default());
            let mut audio = Vec::new();
            for _ in 0..6 {
                let bits = payload(&mut rng, &h);
                tx.modulate(&h, &bits, &mut audio).unwrap();
            }
            let (seen, holds) = widths(&audio);
            assert!(seen <= display, "{id:?} {modulation:?}: {seen} Hz");
            assert!(holds <= power, "{id:?} {modulation:?}: {holds} Hz");
        }
    }
}
