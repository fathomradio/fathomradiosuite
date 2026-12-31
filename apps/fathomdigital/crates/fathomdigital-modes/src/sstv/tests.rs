use fathomdigital_core::SampleRate;

use super::*;

const RATE: SampleRate = SampleRate::HZ_12K;

struct Dice(u64);

impl Dice {
    fn normal(&mut self) -> f32 {
        let mut sum = 0.0;
        for _ in 0..12 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            sum += (self.0 >> 11) as f32 / (1u64 << 53) as f32 - 0.5;
        }
        sum
    }
}

fn sent(mode: SstvMode, rate: SampleRate) -> Vec<f32> {
    let mut pcm = vec![0.0; rate.hz() as usize / 2];
    encode(mode, &test_picture(mode), rate, &mut pcm).unwrap();
    pcm.extend(vec![0.0; rate.hz() as usize / 5]);
    pcm
}

fn heard(pcm: &[f32], rate: SampleRate) -> Vec<PictureEvent> {
    let mut rx = SstvReceiver::new();
    let mut out = Vec::new();
    for part in pcm.chunks(1_111) {
        rx.push(part, rate, &mut out).unwrap();
    }
    rx.reset(&mut out);
    out
}

/// White noise that makes `snr_db` in 2500 Hz, for the encoder's level.
fn with_noise(pcm: &[f32], snr_db: f32) -> Vec<f32> {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let power = 0.32 / 10f32.powf(snr_db / 10.0);
    let size = (power * RATE.hz() as f32 / 2.0 / 2_500.0).sqrt();
    pcm.iter().map(|s| s + size * dice.normal()).collect()
}

/// Every tone higher by `hz`, and played `speed` times as fast.
fn moved(pcm: &[f32], hz: f64, speed: f64) -> Vec<f32> {
    // The analytic signal, by a transform of all of it.
    let len = pcm.len().next_power_of_two();
    let mut plans = fathomdigital_dsp::Transforms::default();
    let mut values = vec![fathomdigital_dsp::Complex32::default(); len];
    values.iter_mut().zip(pcm).for_each(|(v, s)| v.re = *s);
    plans.plan(len, false).run(&mut values);
    values[len / 2..].fill(Default::default());
    plans.plan(len, true).run(&mut values);
    let count = (pcm.len() as f64 / speed) as usize - 1;
    (0..count)
        .map(|n| {
            let at = n as f64 * speed;
            let (k, part) = (at as usize, (at - at.floor()) as f32);
            let value = values[k] * (1.0 - part) + values[k + 1] * part;
            let turn = std::f64::consts::TAU * hz * n as f64 / f64::from(RATE.hz());
            2.0 / len as f32 * (value.re * turn.cos() as f32 - value.im * turn.sin() as f32)
        })
        .collect()
}

/// Mean difference of `rows`, 0 to 255, against the picture that was sent.
fn miss(picture: &Picture, sent: &Picture, rows: std::ops::Range<usize>, skipped: usize) -> f64 {
    let mut sum = 0.0;
    let count = rows.len() * picture.width * 3;
    for y in rows {
        for x in 0..picture.width {
            let (a, b) = (picture.pixel(x, y), sent.pixel(x, y + skipped));
            for n in 0..3 {
                sum += (f64::from(a[n]) - f64::from(b[n])).abs();
            }
        }
    }
    sum / count as f64
}

struct Got {
    mode: SstvMode,
    header: bool,
    picture: Picture,
    rows: usize,
    ppm: f64,
    off_hz: f64,
}

fn only(events: &[PictureEvent]) -> Got {
    let started = events.iter().find_map(|e| match e {
        PictureEvent::Started { mode, header, .. } => Some((*mode, *header)),
        _ => None,
    });
    let done: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            PictureEvent::Done {
                picture,
                rows,
                clock_ppm,
                off_hz,
                ..
            } => Some((picture.clone(), *rows, *clock_ppm, *off_hz)),
            _ => None,
        })
        .collect();
    assert_eq!(done.len(), 1, "pictures");
    let (mode, header) = started.unwrap();
    let (picture, rows, ppm, off_hz) = done.into_iter().next().unwrap();
    Got {
        mode,
        header,
        picture,
        rows,
        ppm,
        off_hz,
    }
}

#[test]
fn every_mode_takes_as_long_as_its_paper_says() {
    use SstvMode as M;
    for (mode, seconds) in [
        (M::Martin1, 114.3),
        (M::Martin2, 58.06),
        (M::Scottie1, 109.6),
        (M::Scottie2, 71.1),
        (M::ScottieDx, 268.9),
        (M::RobotBw8, 8.0),
        (M::RobotBw12, 12.0),
        (M::Robot12, 12.0),
        (M::Robot24, 24.0),
        (M::Robot36, 36.0),
        (M::Robot72, 72.0),
        (M::Wraase60, 61.5),
        (M::Wraase120, 121.7),
        (M::Wraase180, 182.0),
        (M::P3, 203.0),
        (M::P5, 304.6),
        (M::P7, 406.1),
        (M::Pd50, 49.7),
        (M::Pd90, 90.0),
        (M::Pd120, 126.1),
        (M::Pd160, 160.9),
        (M::Pd180, 187.1),
        (M::Pd240, 248.0),
        (M::Pd290, 288.7),
        (M::Mp73, 73.0),
        (M::Mp115, 115.5),
        (M::Mp140, 139.5),
        (M::Mp175, 175.4),
        (M::Mr73, 73.3),
        (M::Mr90, 90.2),
        (M::Mr115, 115.3),
        (M::Mr140, 140.4),
        (M::Mr175, 175.2),
        (M::Ml180, 180.2),
        (M::Ml240, 239.7),
        (M::Ml280, 280.4),
        (M::Ml320, 320.1),
        // The start tone, 20 phasing lines and 480 lines of 267.264 ms.
        (M::Fax480, 138.6),
    ] {
        let all = mode.seconds();
        assert!((all - seconds).abs() < 0.1, "{}: {all}", mode.name());
        assert_eq!(SstvMode::named(mode.id()), Some(mode));
    }
}

#[test]
fn colors_survive_brightness_and_differences() {
    for color in [
        [0, 0, 0],
        [255, 255, 255],
        [200, 30, 90],
        [0, 255, 0],
        [12, 80, 250],
    ] {
        let back = joined(split(color));
        for n in 0..3 {
            assert!(color[n].abs_diff(back[n]) <= 1, "{color:?} {back:?}");
        }
    }
}

#[test]
fn every_mode_paints_what_was_sent() {
    for mode in SstvMode::ALL {
        // The longest ones differ from others only in their times.
        if cfg!(debug_assertions) && mode.seconds() > 140.0 {
            continue;
        }
        let events = heard(&sent(mode, RATE), RATE);
        let got = only(&events);
        let (_, height) = mode.size();
        assert_eq!((got.mode, got.header, got.rows), (mode, true, height));
        let error = miss(&got.picture, &test_picture(mode), 0..height, 0);
        println!("{}: {error:.2}, {:.0} ppm", mode.name(), got.ppm);
        // The same blur covers more of a line that is over sooner.
        let limit = if mode.line_ms() < 150.0 { 12.0 } else { 8.0 };
        assert!(error < limit, "{}: {error}", mode.name());
        // A millisecond is more of a short picture than of a long one.
        let ms = got.ppm.abs() * mode.seconds() / 1_000.0;
        assert!(got.ppm.abs() < 20.0 || ms < 1.2, "{ms} ms");
        assert!(got.off_hz.abs() < 5.0);
        // The rows came one after another, and all of them.
        let mut next = 0;
        for event in &events {
            if let PictureEvent::Rows { first, rgb, .. } = event {
                assert_eq!(*first, next);
                next += rgb.len() / 3 / mode.size().0;
            }
        }
        assert_eq!(next, height);
    }
}

#[test]
fn other_rates_give_the_same_picture() {
    let mode = SstvMode::Robot36;
    for hz in [8_000, 44_100, 48_000] {
        let rate = SampleRate::new(hz).unwrap();
        let got = only(&heard(&sent(mode, rate), rate));
        let error = miss(&got.picture, &test_picture(mode), 0..240, 0);
        assert!(error < 9.0, "{hz}: {error}");
    }
    let mut rx = SstvReceiver::new();
    let low = SampleRate::new(6_000).unwrap();
    assert!(rx.push(&[0.0], low, &mut Vec::new()).is_err());
}

#[test]
fn a_station_off_frequency_with_another_clock_is_put_straight() {
    let mode = SstvMode::Scottie2;
    let clean = sent(mode, RATE);
    for (hz, speed) in [(-900.0, 1.0), (1_000.0, 1.000_5), (130.0, 0.999)] {
        let got = only(&heard(&moved(&clean, hz, speed), RATE));
        assert_eq!((got.mode, got.header), (mode, true));
        // The speed moves the tones a little too.
        assert!((got.off_hz - hz).abs() < 8.0, "{hz}: {}", got.off_hz);
        let ppm = (1.0 / speed - 1.0) * 1.0e6;
        assert!((got.ppm - ppm).abs() < 30.0, "{ppm}: {}", got.ppm);
        let error = miss(&got.picture, &test_picture(mode), 0..256, 0);
        assert!(error < 9.0, "{hz} {speed}: {error}");
    }
}

#[test]
fn a_picture_without_its_header_is_found_by_its_pulses() {
    for mode in [
        SstvMode::Martin1,
        SstvMode::Martin2,
        SstvMode::Scottie1,
        SstvMode::Scottie2,
        SstvMode::Robot36,
        SstvMode::Robot72,
        SstvMode::Robot24,
        SstvMode::Wraase60,
        SstvMode::Wraase120,
        SstvMode::Pd90,
        SstvMode::Pd120,
        SstvMode::Mp73,
        SstvMode::Mp115,
        SstvMode::Mr73,
        SstvMode::Mr90,
        SstvMode::Mr115,
        SstvMode::Mr140,
    ] {
        let pcm = sent(mode, RATE);
        // Begin 30.4 lines into the picture.
        let start = 0.5 + 0.91 + mode.first_ms() / 1_000.0;
        let from = ((start + 30.4 * mode.line_ms() / 1_000.0) * 12_000.0) as usize;
        let got = only(&heard(&pcm[from..], RATE));
        assert_eq!((got.mode, got.header), (mode, false));
        let missed = mode.size().1 - got.rows;
        assert!(missed <= 33 * mode.rows(), "{}: {missed}", mode.name());
        let error = miss(&got.picture, &test_picture(mode), 0..got.rows, missed);
        assert!(error < 9.0, "{}: {error}", mode.name());
    }
}

#[test]
fn noise_makes_a_picture_worse_but_does_not_lose_it() {
    let mode = SstvMode::Martin2;
    let clean = sent(mode, RATE);
    let mut before = 0.0;
    for snr_db in [20.0, 10.0, 5.0, 0.0] {
        let got = only(&heard(&with_noise(&clean, snr_db), RATE));
        assert_eq!((got.mode, got.header, got.rows), (mode, true, 256));
        let error = miss(&got.picture, &test_picture(mode), 0..256, 0);
        println!("{snr_db} dB: {error:.1}, {:.0} ppm", got.ppm);
        assert!(error > before && error < 60.0, "{snr_db}: {error}");
        before = error;
    }
}

#[test]
fn noise_and_other_signals_are_no_pictures() {
    let mut dice = Dice(5);
    let noise: Vec<f32> = (0..12_000 * 60).map(|_| 0.2 * dice.normal()).collect();
    assert_eq!(heard(&noise, RATE), []);
    let tone = |hz: f32, n: usize| (std::f32::consts::TAU * hz * n as f32 / 12_000.0).sin();
    // A carrier, Morse at two speeds and two tones that take turns.
    let steady: Vec<f32> = (0..12_000 * 20).map(|n| tone(1_200.0, n)).collect();
    assert_eq!(heard(&steady, RATE), []);
    for dot in [480, 720] {
        let keyed = (0..12_000 * 20).map(|n| {
            if n / dot % 2 == 0 {
                tone(1_200.0, n)
            } else {
                0.0
            }
        });
        assert_eq!(heard(&keyed.collect::<Vec<_>>(), RATE), [], "{dot}");
    }
    let shifted: Vec<f32> = (0..12_000 * 20)
        .map(|n| {
            tone(
                if n * 7_919 / 264 % 3 == 0 {
                    1_300.0
                } else {
                    1_470.0
                },
                n,
            )
        })
        .collect();
    assert_eq!(heard(&shifted, RATE), []);
}

#[test]
fn a_picture_that_stops_is_kept_and_the_next_one_begins() {
    let mode = SstvMode::Martin2;
    let first = sent(mode, RATE);
    let mut pcm = first[..first.len() / 2].to_vec();
    let mut dice = Dice(9);
    pcm.extend((0..12_000 * 12).map(|_| 0.05 * dice.normal()));
    pcm.extend(sent(SstvMode::Robot36, RATE));
    let events = heard(&pcm, RATE);
    let done: Vec<usize> = events
        .iter()
        .filter_map(|e| match e {
            PictureEvent::Done { rows, .. } => Some(*rows),
            _ => None,
        })
        .collect();
    assert_eq!(done.len(), 2);
    assert!((120..135).contains(&done[0]) && done[1] == 240, "{done:?}");
}

#[test]
fn a_gray_picture_is_found_off_frequency_and_in_noise() {
    let mode = SstvMode::Fax480;
    // The first quarter of it is enough.
    let mut clean = sent(mode, RATE);
    clean.truncate(12_000 * 45);
    for (hz, speed, snr_db) in [
        (0.0, 1.0, 5.0),
        (0.0, 1.0, 0.0),
        (-700.0, 1.000_3, 20.0),
        (900.0, 0.999_7, 20.0),
    ] {
        let got = only(&heard(&with_noise(&moved(&clean, hz, speed), snr_db), RATE));
        // In the most noise its lines are found, and not its start tone.
        assert_eq!((got.mode, got.header), (mode, snr_db > 0.0));
        // 0.5 s of silence, 5 of the tone and 20 lines come first.
        assert!((126..=128).contains(&got.rows), "{hz}: {}", got.rows);
        let error = miss(&got.picture, &test_picture(mode), 0..120, 0);
        println!("{hz} Hz {snr_db} dB: {error:.1}, {:.0} Hz", got.off_hz);
        let limit = if snr_db < 10.0 {
            60.0
        } else {
            assert!((got.off_hz - hz).abs() < 8.0, "{hz}: {}", got.off_hz);
            9.0
        };
        assert!(error < limit, "{hz} {snr_db}: {error}");
    }
}

#[test]
fn a_gray_picture_in_the_place_of_the_phasing_lines_is_whole() {
    let mode = SstvMode::Fax480;
    let line = mode.line_ms() * 12.0;
    let all = sent(mode, RATE);
    let phasing = 6_000 + (send::START_MS * 12.0) as usize;
    let mut pcm = all[..phasing].to_vec();
    pcm.extend(&all[phasing + (20.0 * line) as usize..12_000 * 45]);
    let got = only(&heard(&pcm, RATE));
    assert_eq!((got.mode, got.header), (mode, true));
    let error = miss(&got.picture, &test_picture(mode), 0..120, 0);
    assert!(error < 8.0, "{error}");
}

#[test]
fn a_gray_picture_whose_start_was_missed_is_found() {
    let mode = SstvMode::Fax480;
    let all = sent(mode, RATE);
    let from = 6_000 + ((send::START_MS + 50.4 * mode.line_ms()) * 12.0) as usize;
    let got = only(&heard(&all[from..12_000 * 60], RATE));
    assert_eq!((got.mode, got.header), (mode, false));
    let error = miss(&got.picture, &test_picture(mode), 0..got.rows, 31);
    assert!(error < 9.0, "{error}");
}

#[test]
fn a_start_tone_alone_is_no_picture() {
    let mut pcm = sent(SstvMode::Fax480, RATE);
    pcm.truncate(6_000 + (send::START_MS * 12.0) as usize);
    let mut dice = Dice(3);
    pcm.extend((0..12_000 * 20).map(|_| 0.1 * dice.normal()));
    assert_eq!(heard(&pcm, RATE), []);
    // The start tone of a weather chart is another one: 300 turns a second.
    let mut turn = 0.0f32;
    let chart: Vec<f32> = (0..12_000 * 10)
        .map(|n| {
            turn += if n / 20 % 2 == 0 { 2_300.0 } else { 1_500.0 } / 12_000.0;
            (std::f32::consts::TAU * turn.fract()).sin()
        })
        .collect();
    assert_eq!(heard(&chart, RATE), []);
}
