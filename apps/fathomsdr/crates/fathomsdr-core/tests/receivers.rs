//! Virtual receiver checks on synthetic I/Q: each demodulator recovers its
//! tone, the passband rejects what is outside it, and receivers follow
//! retunes and gaps. No hardware or recording is involved.

use std::f64::consts::TAU;

use fathomsdr_core::{Block, Demod, Iq, ReceiverConfig, ReceiverError, VirtualReceiver};

const FS: f64 = 48_000.0;
const CENTER: f64 = 7_100_000.0;

/// `seconds` of I/Q at `rate`, from a signal given as a function of time
/// that returns the complex baseband value relative to `center`.
fn synth(rate: f64, seconds: f64, f: impl Fn(f64) -> (f64, f64)) -> Vec<Iq> {
    (0..(rate * seconds) as usize)
        .map(|n| {
            let (i, q) = f(n as f64 / rate);
            [i as f32, q as f32]
        })
        .collect()
}

/// A complex tone at `offset` Hz from the capture centre.
fn carrier(offset: f64, amplitude: f64) -> impl Fn(f64) -> (f64, f64) {
    move |t| {
        let phase = TAU * offset * t;
        (amplitude * phase.cos(), amplitude * phase.sin())
    }
}

fn add(a: impl Fn(f64) -> (f64, f64), b: impl Fn(f64) -> (f64, f64)) -> impl Fn(f64) -> (f64, f64) {
    move |t| {
        let (x, y) = (a(t), b(t));
        (x.0 + y.0, x.1 + y.1)
    }
}

/// The audio after the filters have settled.
fn settled(audio: &[f32]) -> &[f32] {
    &audio[audio.len() / 4..]
}

/// Amplitude of the `freq` component, by correlation over whole samples.
fn amplitude(audio: &[f32], rate: f64, freq: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (n, &x) in audio.iter().enumerate() {
        let phase = TAU * freq * n as f64 / rate;
        re += f64::from(x) * phase.cos();
        im += f64::from(x) * phase.sin();
    }
    2.0 * re.hypot(im) / audio.len() as f64
}

fn rms(audio: &[f32]) -> f64 {
    (audio.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / audio.len() as f64).sqrt()
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.log10()
}

fn receiver(dial_hz: f64, bandwidth_hz: f64, demod: Demod) -> VirtualReceiver {
    VirtualReceiver::new(
        ReceiverConfig {
            dial_hz,
            bandwidth_hz,
            demod,
            audio_rate_hz: 8_000.0,
        },
        CENTER,
        FS,
    )
    .unwrap()
}

fn listen(rx: &mut VirtualReceiver, samples: &[Iq]) -> Vec<f32> {
    let mut audio = Vec::new();
    rx.process(samples, &mut audio);
    audio
}

#[test]
fn sidebands_come_out_as_audio_and_the_other_side_does_not() {
    // Signed offsets: dials 10 kHz below and 15 kHz above the centre.
    for dial in [CENTER - 10_000.0, CENTER + 15_000.0] {
        let offset = dial - CENTER;
        let upper = synth(FS, 1.0, carrier(offset + 1_000.0, 0.5));
        let lower = synth(FS, 1.0, carrier(offset - 1_000.0, 0.5));

        let mut usb = receiver(dial, 2_700.0, Demod::Usb);
        assert_eq!(usb.audio_rate(), 8_000.0);
        assert_eq!(usb.decimation(), 6);
        let audio = listen(&mut usb, &upper);
        let heard = amplitude(settled(&audio), 8_000.0, 1_000.0);
        assert!((heard - 0.5).abs() < 0.02, "{offset}: {heard}");
        assert!(heard / rms(settled(&audio)) > 1.41 * 0.99, "a clean tone");

        let mut lsb = receiver(dial, 2_700.0, Demod::Lsb);
        let audio = listen(&mut lsb, &lower);
        assert!((amplitude(settled(&audio), 8_000.0, 1_000.0) - 0.5).abs() < 0.02);

        // The opposite sideband is at least 40 dB down.
        let mut usb = receiver(dial, 2_700.0, Demod::Usb);
        let leak = rms(settled(&listen(&mut usb, &lower)));
        assert!(
            db(leak / 0.354) < -40.0,
            "{offset}: {} dB",
            db(leak / 0.354)
        );
    }
}

#[test]
fn a_neighbour_outside_the_passband_is_rejected() {
    let dial = CENTER + 3_000.0;
    // Wanted: USB tone 800 Hz above the dial. Neighbour: 4 kHz above the
    // dial and ten times stronger.
    let signal = add(
        carrier(3_000.0 + 800.0, 0.05),
        carrier(3_000.0 + 4_000.0, 0.5),
    );
    let mut usb = receiver(dial, 2_700.0, Demod::Usb);
    let audio = listen(&mut usb, &synth(FS, 1.0, signal));
    let wanted = amplitude(settled(&audio), 8_000.0, 800.0);
    assert!((wanted - 0.05).abs() < 0.003, "{wanted}");
    // Whatever of the neighbour survives, folded anywhere in the audio.
    let rest = (rms(settled(&audio)).powi(2) - (wanted / 2f64.sqrt()).powi(2))
        .max(0.0)
        .sqrt();
    assert!(db(rest / 0.354) < -50.0, "{} dB", db(rest / 0.354));
}

#[test]
fn am_fm_and_cw_recover_their_tones() {
    let dial = CENTER - 5_000.0;
    let offset = dial - CENTER;

    // AM, 50% modulated by 1 kHz.
    let am = synth(FS, 1.0, move |t| {
        let envelope = 0.4 * (1.0 + 0.5 * (TAU * 1_000.0 * t).cos());
        let phase = TAU * offset * t;
        (envelope * phase.cos(), envelope * phase.sin())
    });
    let mut rx = receiver(dial, 6_000.0, Demod::Am);
    let audio = listen(&mut rx, &am);
    let heard = amplitude(settled(&audio), rx.audio_rate(), 1_000.0);
    assert!((heard - 0.2).abs() < 0.01, "AM {heard}");
    let mean: f64 =
        settled(&audio).iter().map(|&x| f64::from(x)).sum::<f64>() / settled(&audio).len() as f64;
    assert!(mean.abs() < 0.01, "carrier removed: {mean}");

    // FM, 2.5 kHz deviation by a 1 kHz tone; full scale is 5 kHz.
    let fm = synth(FS, 1.0, move |t| {
        let phase = TAU * offset * t + 2_500.0 / 1_000.0 * (TAU * 1_000.0 * t).sin();
        (0.3 * phase.cos(), 0.3 * phase.sin())
    });
    let mut rx = receiver(
        dial,
        12_000.0,
        Demod::Fm {
            deviation_hz: 5_000.0,
        },
    );
    assert_eq!(rx.audio_rate(), 24_000.0, "never below twice the bandwidth");
    let audio = listen(&mut rx, &fm);
    let heard = amplitude(settled(&audio), rx.audio_rate(), 1_000.0);
    assert!((heard - 0.5).abs() < 0.02, "FM {heard}");

    // CW: a steady carrier at the dial, heard at 600 Hz.
    let cw = synth(FS, 1.0, carrier(offset, 0.2));
    let mut rx = receiver(dial, 500.0, Demod::Cw { pitch_hz: 600.0 });
    let audio = listen(&mut rx, &cw);
    let heard = amplitude(settled(&audio), rx.audio_rate(), 600.0);
    assert!((heard - 0.2).abs() < 0.01, "CW {heard}");
}

#[test]
fn receivers_on_one_capture_hear_only_their_own_station() {
    let a = CENTER - 12_000.0;
    let b = CENTER + 7_000.0;
    let samples = synth(
        FS,
        1.0,
        add(carrier(a - CENTER, 0.3), carrier(b - CENTER, 0.3)),
    );
    let mut rx_a = receiver(a, 500.0, Demod::Cw { pitch_hz: 600.0 });
    let mut rx_b = receiver(b, 500.0, Demod::Cw { pitch_hz: 700.0 });
    let audio_a = listen(&mut rx_a, &samples);
    let audio_b = listen(&mut rx_b, &samples);
    assert!((amplitude(settled(&audio_a), 8_000.0, 600.0) - 0.3).abs() < 0.01);
    assert!((amplitude(settled(&audio_b), 8_000.0, 700.0) - 0.3).abs() < 0.01);
    assert!(amplitude(settled(&audio_a), 8_000.0, 700.0) < 0.003);
}

#[test]
fn a_wide_capture_is_decimated_in_stages() {
    let rate = 1_200_000.0;
    let dial = CENTER + 250_000.0;
    let samples = synth(rate, 0.25, carrier(250_000.0 + 1_000.0, 0.5));
    let mut usb = VirtualReceiver::new(
        ReceiverConfig {
            dial_hz: dial,
            bandwidth_hz: 2_700.0,
            demod: Demod::Usb,
            audio_rate_hz: 12_000.0,
        },
        CENTER,
        rate,
    )
    .unwrap();
    assert_eq!(usb.decimation(), 100);
    assert_eq!(usb.audio_rate(), 12_000.0);
    let audio = listen(&mut usb, &samples);
    assert_eq!(audio.len(), samples.len() / 100);
    let heard = amplitude(settled(&audio), 12_000.0, 1_000.0);
    assert!((heard - 0.5).abs() < 0.02, "{heard}");
}

fn block(center_hz: f64, discontinuity: bool, samples: Vec<Iq>) -> Block {
    Block {
        epoch: 0,
        start_sample: 0,
        center_hz: Some(center_hz),
        sample_rate: FS,
        utc_ns: None,
        gain_db: None,
        discontinuity,
        clipped: 0,
        samples,
    }
}

#[test]
fn a_retune_keeps_the_dial_and_a_gap_clears_the_filters() {
    let dial = CENTER;
    let mut rx = receiver(dial, 500.0, Demod::Cw { pitch_hz: 600.0 });
    let mut audio = Vec::new();
    // The station stays at the dial while the capture moves 20 kHz up.
    rx.process_block(
        &block(CENTER, true, synth(FS, 0.5, carrier(0.0, 0.2))),
        &mut audio,
    )
    .unwrap();
    let moved = CENTER + 20_000.0;
    let mut after = Vec::new();
    rx.process_block(
        &block(moved, true, synth(FS, 0.5, carrier(dial - moved, 0.2))),
        &mut after,
    )
    .unwrap();
    assert!((amplitude(settled(&after), 8_000.0, 600.0) - 0.2).abs() < 0.01);

    // After a gap the first audio starts from silence, not from what came
    // before it.
    let mut gap = Vec::new();
    rx.process_block(&block(moved, true, vec![[0.0; 2]; 480]), &mut gap)
        .unwrap();
    assert!(gap.iter().all(|&x| x == 0.0), "nothing carried over");

    // A block at another rate, or a retune that loses the dial, is refused.
    let mut other = block(moved, false, vec![[0.0; 2]; 10]);
    other.sample_rate = 96_000.0;
    assert_eq!(
        rx.process_block(&other, &mut gap),
        Err(ReceiverError::Settings)
    );
    let far = block(CENTER + 100_000.0, false, vec![[0.0; 2]; 10]);
    assert!(matches!(
        rx.process_block(&far, &mut gap),
        Err(ReceiverError::OutsideCapture { .. })
    ));
    let mut still = Vec::new();
    rx.process_block(
        &block(moved, false, synth(FS, 0.5, carrier(dial - moved, 0.2))),
        &mut still,
    )
    .unwrap();
    assert!((amplitude(settled(&still), 8_000.0, 600.0) - 0.2).abs() < 0.01);
}

#[test]
fn settings_are_checked() {
    let config = |dial_hz, bandwidth_hz, audio_rate_hz| ReceiverConfig {
        dial_hz,
        bandwidth_hz,
        demod: Demod::Usb,
        audio_rate_hz,
    };
    assert_eq!(
        VirtualReceiver::new(config(CENTER, 0.0, 8_000.0), CENTER, FS).err(),
        Some(ReceiverError::Settings)
    );
    assert_eq!(
        VirtualReceiver::new(config(CENTER, 2_700.0, f64::NAN), CENTER, FS).err(),
        Some(ReceiverError::Settings)
    );
    assert_eq!(
        VirtualReceiver::new(config(CENTER + 23_000.0, 2_700.0, 8_000.0), CENTER, FS).err(),
        Some(ReceiverError::OutsideCapture {
            offset_hz: 23_000.0
        })
    );
    assert_eq!(
        VirtualReceiver::new(config(CENTER - 30_000.0, 2_700.0, 8_000.0), CENTER, FS).err(),
        Some(ReceiverError::OutsideCapture {
            offset_hz: -30_000.0
        })
    );
    assert_eq!(
        VirtualReceiver::new(config(CENTER, 30_000.0, 8_000.0), CENTER, FS).err(),
        Some(ReceiverError::TooNarrow)
    );
    let fm = ReceiverConfig {
        demod: Demod::Fm { deviation_hz: 0.0 },
        ..config(CENTER, 12_000.0, 8_000.0)
    };
    assert_eq!(
        VirtualReceiver::new(fm, CENTER, FS).err(),
        Some(ReceiverError::Settings)
    );
}

/// Filtered I/Q keeps the sign of the offset, follows a retune on the same
/// dial, and rejects what is outside the passband.
#[test]
fn a_passband_comes_out_as_iq() {
    let rate = 96_000.0;
    let config = ReceiverConfig {
        dial_hz: 7_010_000.0,
        bandwidth_hz: 4_000.0,
        demod: Demod::Am,
        audio_rate_hz: 12_000.0,
    };
    let mut rx = VirtualReceiver::new(config, 7_000_000.0, rate).unwrap();
    for (epoch, center) in [7_000_000.0, 7_020_000.0].into_iter().enumerate() {
        // One carrier 1 kHz below the dial, a stronger one 8 kHz above it.
        let samples = (0..19_200)
            .map(|i| {
                let t = i as f64 / rate;
                let mut s = [0.0f32; 2];
                for (hz, a) in [(7_009_000.0, 0.1), (7_018_000.0, 0.8)] {
                    let p = std::f64::consts::TAU * (hz - center) * t;
                    s[0] += (a * p.cos()) as f32;
                    s[1] += (a * p.sin()) as f32;
                }
                s
            })
            .collect();
        let block = Block {
            epoch,
            start_sample: epoch as u64 * 19_200,
            center_hz: Some(center),
            sample_rate: rate,
            utc_ns: None,
            gain_db: None,
            discontinuity: false,
            clipped: 0,
            samples,
        };
        let mut out = Vec::new();
        rx.process_block_iq(&block, &mut out).unwrap();
        assert_eq!(out.len(), 2_400);
        let level = |hz: f64| {
            let settled = &out[600..];
            let (mut re, mut im) = (0.0, 0.0);
            for (n, s) in settled.iter().enumerate() {
                let (sin, cos) = (-std::f64::consts::TAU * hz * n as f64 / 12_000.0).sin_cos();
                re += f64::from(s[0]) * cos - f64::from(s[1]) * sin;
                im += f64::from(s[0]) * sin + f64::from(s[1]) * cos;
            }
            re.hypot(im) / settled.len() as f64
        };
        assert!((level(-1_000.0) - 0.1).abs() < 0.002, "{}", level(-1_000.0));
        assert!(level(1_000.0) < 0.001);
        // 8 kHz above would alias to -4 kHz.
        assert!(level(-4_000.0) < 0.002, "{}", level(-4_000.0));
    }
}

#[test]
fn audio_comes_at_a_whole_rate_from_a_capture_that_does_not_divide() {
    // A sound card clock's odd division, and one that divides to 20161.3 Hz.
    for rate in [196_078.0, 1_250_000.0] {
        for (demod, pitch) in [(Demod::Usb, 1_300.0), (Demod::Am, 700.0)] {
            let config = ReceiverConfig {
                dial_hz: CENTER + 20_000.0,
                bandwidth_hz: 9_000.0,
                demod,
                audio_rate_hz: 8_000.0,
            };
            let mut rx = VirtualReceiver::new(config, CENTER, rate).unwrap();
            let heard_at = rx.audio_rate();
            assert_eq!(heard_at.fract(), 0.0);
            assert!(heard_at >= 18_000.0 && heard_at < rate / rx.decimation() as f64);
            let samples = match demod {
                Demod::Usb => synth(rate, 1.0, carrier(20_000.0 + pitch, 0.5)),
                _ => synth(rate, 1.0, |t| {
                    let level = 0.5 * (1.0 + 0.5 * (TAU * pitch * t).sin());
                    carrier(20_000.0, level)(t)
                }),
            };
            let audio = listen(&mut rx, &samples);
            // One second of sound, less what the filters hold back.
            assert!((audio.len() as f64 - heard_at).abs() < 0.01 * heard_at);
            let heard = amplitude(settled(&audio), heard_at, pitch);
            let sent = if demod == Demod::Usb { 0.5 } else { 0.25 };
            assert!(db(heard / sent).abs() < 0.5, "{rate} {demod:?} {heard}");
            // Nothing beside the tone: no clicks where a sample is left out.
            let all = rms(settled(&audio));
            assert!(
                db((all * 2f64.sqrt() / heard).abs()) < 0.05,
                "{all} {heard}"
            );
        }
    }
}
