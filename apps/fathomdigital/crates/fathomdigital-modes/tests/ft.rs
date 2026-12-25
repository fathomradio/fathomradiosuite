//! FT8 and FT4 against golden recordings and synthetic impairments.
//!
//! Rebuild the recordings with
//! `cargo test -p fathomdigital-modes --test ft -- --ignored write`.

use std::f64::consts::TAU;
use std::path::PathBuf;

use fathomdigital_core::{ModeDecoder, ModeEncoder, SampleRate};
use fathomdigital_modes::ft::decode::{Decode, Depth, PeriodDecoder};
use fathomdigital_modes::ft::known::Expected;
use fathomdigital_modes::ft::message::{pack, CallBook};
use fathomdigital_modes::ft::{tones, waveform, FtDecoder, FtEncoder, FtMode, USUAL_HZ};

const RATE: SampleRate = SampleRate::HZ_12K;
/// `N0CALL` has too many letters for the short form. The other calls are
/// made up.
const TEXT: &str = "CQ N0CALL";

fn vector(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name)
}

fn encode(mode: FtMode, text: &str, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    FtEncoder::new(mode, USUAL_HZ)
        .encode(text, rate, &mut pcm)
        .unwrap();
    pcm
}

struct Noise(u64);

impl Noise {
    fn flat(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn next(&mut self) -> f64 {
        let radius = (-2.0 * (1.0 - self.flat()).ln()).sqrt();
        radius * (TAU * self.flat()).cos()
    }
}

/// One signal of a made-up period.
struct Signal {
    text: String,
    snr_db: f64,
    base_hz: f64,
    start_s: f64,
}

fn signal(text: &str, snr_db: f64, base_hz: f64, start_s: f64) -> Signal {
    Signal {
        text: text.into(),
        snr_db,
        base_hz,
        start_s,
    }
}

/// A period with noise of power 1 before scaling.
fn period(mode: FtMode, rate: SampleRate, seed: u64, signals: &[Signal]) -> Vec<f32> {
    let hz = f64::from(rate.hz());
    let mut noise = Noise(seed);
    let len = (f64::from(mode.period_ms()) / 1_000.0 * hz) as usize;
    let mut audio: Vec<f64> = (0..len).map(|_| noise.next()).collect();
    for signal in signals {
        let height = (2.0 * 10f64.powf(signal.snr_db / 10.0) * 2_500.0 / (hz / 2.0)).sqrt();
        let sent = tones(mode, pack(&signal.text).unwrap());
        let start = (signal.start_s * hz) as i64;
        for (n, s) in waveform(mode, &sent, signal.base_hz, hz).iter().enumerate() {
            if let Some(slot) = usize::try_from(start + n as i64)
                .ok()
                .and_then(|at| audio.get_mut(at))
            {
                *slot += height * f64::from(*s);
            }
        }
    }
    audio.iter().map(|s| (s * 0.03) as f32).collect()
}

fn read(mode: FtMode, audio: &[f32], rate: SampleRate) -> Vec<Decode> {
    PeriodDecoder::new(mode).decode(audio, rate, &mut CallBook::default())
}

fn texts(found: &[Decode]) -> Vec<&str> {
    found.iter().map(|d| d.text.as_str()).collect()
}

#[test]
#[ignore = "writes the golden recordings"]
fn write() {
    for mode in FtMode::ALL {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let name = vector(&format!("{}.wav", mode.id()));
        let mut writer = hound::WavWriter::create(name, spec).unwrap();
        for sample in encode(mode, TEXT, SampleRate::HZ_8K) {
            let value = (sample * f32::from(i16::MAX)).round() as i16;
            writer.write_sample(value).unwrap();
        }
        writer.finalize().unwrap();
        std::fs::write(vector(&format!("{}.txt", mode.id())), format!("{TEXT}\n")).unwrap();
    }
}

#[test]
fn golden_recordings_read_as_they_were_sent() {
    for mode in FtMode::ALL {
        let name = vector(&format!("{}.wav", mode.id()));
        let mut reader = hound::WavReader::open(name).unwrap();
        let rate = SampleRate::new(reader.spec().sample_rate).unwrap();
        let samples: Vec<f32> = reader
            .samples::<i16>()
            .map(|s| f32::from(s.unwrap()) / 32_768.0)
            .collect();
        let expected = std::fs::read_to_string(vector(&format!("{}.txt", mode.id()))).unwrap();
        let mut decoder = FtDecoder::new(mode);
        let mut events = Vec::new();
        for block in samples.chunks(777) {
            decoder.push_samples(block, rate, &mut events).unwrap();
        }
        assert_eq!(events.len(), 1, "{}: {events:?}", mode.id());
        assert_eq!(events[0].text, expected.trim_end());
        assert!((events[0].offset_hz.unwrap() - 1_500.0).abs() < 0.5);
        let sent = encode(mode, TEXT, rate);
        let same = |(a, b): (&f32, &f32)| (a - b).abs() < 1.0e-3;
        assert!(samples.iter().zip(&sent).all(same), "{}", mode.id());
    }
}

/// Published thresholds are -20.8 dB for FT8 and -17.5 dB for FT4.
#[test]
fn weak_signals_are_read_where_the_article_says() {
    for (mode, snr_db, least) in [(FtMode::Ft8, -20.0, 40), (FtMode::Ft4, -16.5, 40)] {
        let mut good = 0;
        for seed in 1..=4 {
            let signals: Vec<Signal> = (0..12)
                .map(|n| {
                    let place = 250.0 + 215.3 * f64::from(n);
                    let start = 0.2 + 0.05 * f64::from(n);
                    signal(&format!("K1ABC K1ABD FN{n:02}"), snr_db, place, start)
                })
                .collect();
            let found = read(mode, &period(mode, RATE, seed * 77_771, &signals), RATE);
            for d in &found {
                let sent = signals.iter().find(|s| s.text == d.text);
                let sent = sent.unwrap_or_else(|| panic!("nobody sent {}", d.text));
                good += 1;
                assert!((f64::from(d.freq_hz) - sent.base_hz).abs() < 1.5, "{d:?}");
                assert!(
                    (f64::from(d.dt_s) - (sent.start_s - 0.5)).abs() < 0.1,
                    "{d:?}"
                );
                assert!((f64::from(d.snr_db) - snr_db).abs() < 4.0, "{d:?}");
            }
        }
        assert!(good >= least, "{}: {good} of 48", mode.id());
    }
}

#[test]
fn noise_is_not_read() {
    for mode in FtMode::ALL {
        for seed in 1..=6 {
            let found = read(mode, &period(mode, RATE, seed * 9_176_131, &[]), RATE);
            assert_eq!(found, [], "{}", mode.id());
        }
        assert_eq!(read(mode, &[], RATE), []);
        assert_eq!(read(mode, &vec![0.0; 180_000], RATE), []);
        assert_eq!(read(mode, &vec![f32::NAN; 60_000], RATE), []);
    }
}

#[test]
fn a_crowded_period_and_signals_on_top_of_each_other_are_read() {
    for (mode, count, least) in [(FtMode::Ft8, 60, 58), (FtMode::Ft4, 36, 34)] {
        let step = 2_900.0 / f64::from(count);
        let signals: Vec<Signal> = (0..count)
            .map(|n| {
                let snr = -14.0 + f64::from(n * 7 % 24);
                let start = 0.4 + f64::from(n * 5 % 7) * 0.05;
                let text = format!("K1ABC K1ABD EM{n:02}");
                signal(&text, snr, 200.0 + step * f64::from(n), start)
            })
            .collect();
        let found = read(mode, &period(mode, RATE, 5_550_123, &signals), RATE);
        let good = signals
            .iter()
            .filter(|s| found.iter().any(|d| d.text == s.text));
        let good = good.count();
        assert!(good >= least, "{}: {good} of {count}", mode.id());
        assert_eq!(good, found.len());

        let covered = [
            signal("K1ABC K1ABD FN31", 5.0, 1_000.0, 0.5),
            signal("K1ABD K1ABC -10", -8.0, 1_004.0, 0.62),
        ];
        let found = read(mode, &period(mode, RATE, 99_821, &covered), RATE);
        assert_eq!(found.len(), 2, "{}: {:?}", mode.id(), texts(&found));
    }
}

#[test]
fn a_wide_receiver_is_read_up_to_9_khz_and_only_when_asked() {
    let rate = SampleRate::new(24_000).unwrap();
    for (mode, count, least) in [(FtMode::Ft8, 80, 78), (FtMode::Ft4, 54, 52)] {
        let step = 8_700.0 / f64::from(count);
        let place = |n: i32| 150.0 + step * f64::from(n);
        let signals: Vec<Signal> = (0..count)
            .map(|n| {
                // Down to 7 dB below the strongest place of the noise, and up
                // Up to half a second off the clock.
                let snr = -14.0 + f64::from(n * 7 % 24);
                let start = f64::from(n * 5 % 11) * 0.1;
                signal(&format!("K1ABC K1ABD EM{n:02}"), snr, place(n), start)
            })
            .collect();
        let audio = period(mode, rate, 90_210, &signals);
        let mut wide = PeriodDecoder::new(mode);
        wide.set_top(9_000.0);
        let found = wide.decode(&audio, rate, &mut CallBook::default());
        let mut good = 0;
        for d in &found {
            let n = signals.iter().position(|s| s.text == d.text);
            let n = n.unwrap_or_else(|| panic!("{} was never sent", d.text));
            good += 1;
            assert!(
                (f64::from(d.freq_hz) - place(n as i32)).abs() < 0.5,
                "{d:?}"
            );
            assert!((f64::from(d.dt_s) + 0.5 - signals[n].start_s).abs() < 0.05);
        }
        assert!(good >= least, "{}: {good} of {count}", mode.id());
        let usual = read(mode, &audio, rate);
        assert!(!usual.is_empty() && usual.iter().all(|d| d.freq_hz <= 3_501.0));
    }
}

#[test]
fn every_usual_rate_and_an_early_or_late_start_are_read() {
    for mode in FtMode::ALL {
        for hz in [8_000, 11_025, 44_100, 48_000] {
            let rate = SampleRate::new(hz).unwrap();
            let sent = [signal("K1ABC K1ABD RR73", -10.0, 2_345.0, 0.5)];
            let found = read(mode, &period(mode, rate, 4_242, &sent), rate);
            assert_eq!(texts(&found), ["K1ABC K1ABD RR73"], "{} {hz}", mode.id());
            assert!((found[0].freq_hz - 2_345.0).abs() < 0.3, "{found:?}");
        }
        // The start is missing in one. The other ends as the period does, or as
        // late as FT4 is listened to.
        let late = match mode {
            FtMode::Ft8 => 2.6,
            FtMode::Ft4 => 1.4,
        };
        for start in [-0.5, late] {
            let sent = [signal("K1ABC K1ABD 73", -5.0, 700.0, start)];
            let found = read(mode, &period(mode, RATE, 31_337, &sent), RATE);
            assert_eq!(texts(&found), ["K1ABC K1ABD 73"], "{} {start}", mode.id());
        }
    }
}

/// Two paths that fade on their own, the second one 2 ms later.
#[test]
fn a_fading_signal_is_read() {
    for mode in FtMode::ALL {
        let clean = period(
            mode,
            RATE,
            1,
            &[signal("CQ K1ABC FN31", 60.0, 1_200.0, 0.5)],
        );
        let mut noise = Noise(808_080);
        let level = clean.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let faded: Vec<f32> = (0..clean.len())
            .map(|n| {
                let t = n as f64 / 12_000.0;
                let one = (TAU * 0.31 * t).cos();
                let other = (TAU * 0.23 * t + 1.0).sin();
                let late = clean.get(n.wrapping_sub(24)).copied().unwrap_or(0.0);
                let s = f64::from(clean[n]) * one + f64::from(late) * other;
                // About -11 dB while neither path has faded.
                (s + 5.0 * f64::from(level) * noise.next()) as f32
            })
            .collect();
        assert_eq!(
            texts(&read(mode, &faded, RATE)),
            ["CQ K1ABC FN31"],
            "{}",
            mode.id()
        );
    }
}

/// What is left of a strong signal is not taken for another one, and a much
/// weaker one beside it is still read.
#[test]
fn strong_signals_leave_nothing_behind_to_read() {
    for mode in FtMode::ALL {
        for (n, text) in ["CQ N0CALL", "CQ K1ABC FN31", "K1ABD K1ABC R-07"]
            .iter()
            .enumerate()
        {
            let audio = encode(mode, text, SampleRate::HZ_12K);
            let rounded: Vec<f32> = audio
                .iter()
                .map(|s| (s * 32_767.0).round() / 32_768.0)
                .collect();
            for audio in [audio, rounded] {
                assert_eq!(texts(&read(mode, &audio, RATE)), [*text], "{}", mode.id());
            }
            let both = [
                signal(text, 30.0, 1_500.0, 0.5),
                signal(
                    "K1ABC K1ABD EM12",
                    -8.0,
                    1_500.0 + 2.0 * mode.width_hz(),
                    0.6,
                ),
            ];
            let audio = period(mode, RATE, 60_013 + n as u64, &both);
            assert_eq!(read(mode, &audio, RATE).len(), 2, "{} {text}", mode.id());
        }
    }
}

#[test]
fn a_message_can_be_read_before_its_period_is_over() {
    let signals = [
        signal("CQ K1ABC FN31", -8.0, 900.0, 0.5),
        signal("K1ABD K1ABC -12", -12.0, 1_700.0, 0.7),
    ];
    let audio = period(FtMode::Ft8, RATE, 77, &signals);
    let mut decoder = PeriodDecoder::new(FtMode::Ft8);
    decoder.set_depth(Depth::Fast);
    let found = decoder.decode(&audio[..12 * 12_000], RATE, &mut CallBook::default());
    assert_eq!(texts(&found), ["CQ K1ABC FN31", "K1ABD K1ABC -12"]);
}

#[test]
fn a_message_says_how_it_was_read() {
    // The weak one lies under the strong one.
    let signals = [
        signal("CQ K1ABC FN31", 5.0, 1_200.0, 0.5),
        signal("K1ABD K1ABC -12", -10.0, 1_212.0, 0.6),
        signal("CQ N0CALL", -5.0, 2_200.0, 0.5),
    ];
    let found = read(FtMode::Ft8, &period(FtMode::Ft8, RATE, 5, &signals), RATE);
    assert_eq!(found.len(), 3, "{found:?}");
    let of = |text: &str| found.iter().find(|d| d.text == text).unwrap();
    assert!(!of("CQ K1ABC FN31").subtracted && !of("CQ N0CALL").subtracted);
    assert!(of("K1ABD K1ABC -12").subtracted);
    assert!(found.iter().all(|d| !d.focused));
}

#[test]
fn the_closer_look_reads_weaker_signals_at_the_chosen_place() {
    let (mut wide, mut close) = (0, 0);
    for seed in 1..=8 {
        let signals = [signal("K1ABC K1ABD FN31", -21.0, 1_500.0, 0.6)];
        let audio = period(FtMode::Ft8, RATE, 900 + seed, &signals);
        let mut decoder = PeriodDecoder::new(FtMode::Ft8);
        decoder.set_depth(Depth::Fast);
        let mut found = |focus| {
            decoder.set_focus(focus);
            let found = decoder.decode(&audio, RATE, &mut CallBook::default());
            assert!(found.iter().all(|d| d.text == "K1ABC K1ABD FN31"));
            found
        };
        let without = found(None);
        assert!(without.iter().all(|d| !d.focused));
        let with = found(Some(1_510.0));
        assert!(with.len() >= without.len());
        assert_eq!(found(Some(800.0)).len(), without.len(), "another place");
        wide += without.len();
        close += with.len();
    }
    assert!(close >= wide + 2, "{close} of 8, and {wide} without");
}

/// The texts read at the chosen place with `expected`, and whether each was
/// assumed in part and read from two periods.
fn near(decoder: &mut PeriodDecoder, audio: &[f32], start_s: i64) -> Vec<(String, bool, bool)> {
    decoder.set_focus(Some(1_500.0));
    decoder.set_start(Some(start_s * 1_000));
    let found = decoder.decode(audio, RATE, &mut CallBook::default());
    let found = found.into_iter().map(|d| (d.text, d.assumed, d.combined));
    found.collect()
}

fn expecting(mine: &str, other: &str) -> PeriodDecoder {
    let mut decoder = PeriodDecoder::new(FtMode::Ft8);
    decoder.set_depth(Depth::Fast);
    decoder.expect(&Expected {
        mine: Some(mine.into()),
        other: Some(other.into()),
        contest: None,
    });
    decoder
}

#[test]
fn what_is_known_of_a_contact_reads_weaker_answers_and_no_others() {
    let mut read = [0, 0];
    let mut assumed = 0;
    for seed in 1..=6 {
        for (text, snr) in [("K1ABC K1ABD FN42", -23.0), ("K1ABC K1ABD RR73", -23.0)] {
            let audio = period(
                FtMode::Ft8,
                RATE,
                1_700 + seed,
                &[signal(text, snr, 1_500.0, 0.6)],
            );
            let mut plain = PeriodDecoder::new(FtMode::Ft8);
            plain.set_depth(Depth::Fast);
            for (n, decoder) in [plain, expecting("K1ABC", "K1ABD")].iter_mut().enumerate() {
                for (found, known, _) in near(decoder, &audio, 0) {
                    assert_eq!(found, text);
                    assert!(n == 1 || !known);
                    read[n] += 1;
                    assumed += u32::from(known);
                }
            }
            // Nothing of what these two expect is there.
            for (mine, other) in [("W9XYZ", "K1ABD"), ("W9XYZ", "K1ABC")] {
                for (found, known, _) in near(&mut expecting(mine, other), &audio, 0) {
                    assert!(found == text && !known, "{mine} {other}: {found}");
                }
            }
        }
    }
    assert!(read[1] >= read[0] + 3 && assumed >= 3, "{read:?} {assumed}");
}

#[test]
fn a_message_sent_twice_is_read_from_both_periods() {
    let (mut alone, mut both) = (0, 0);
    for seed in 1..=8 {
        let text = "K1ABD K1ABC FN31";
        let sent = [signal(text, -22.0, 1_500.0, 0.6)];
        let audio = [0, 1].map(|n| period(FtMode::Ft8, RATE, 2_100 + 50 * n + seed, &sent));
        // At 0 s and 30 s the same station sends, and at 45 s it does not.
        for (second, count) in [(30, &mut both), (45, &mut alone)] {
            let mut decoder = PeriodDecoder::new(FtMode::Ft8);
            decoder.set_depth(Depth::Fast);
            near(&mut decoder, &audio[0], 0);
            for (found, _, combined) in near(&mut decoder, &audio[1], second) {
                assert_eq!(found, text);
                assert!(second == 30 || !combined);
                *count += 1;
            }
        }
    }
    assert!(both >= alone + 2, "{both} against {alone}");
}

#[test]
fn both_are_tried_over_the_whole_band_except_with_fast() {
    let (mut alone, mut both, mut mine, mut fast) = (0, 0, 0, 0);
    for seed in 1..=5 {
        let text = "K1ABC K1ABD FN31";
        let sent = [signal(text, -22.0, 700.0, 0.6)];
        let audio = [0, 1].map(|n| period(FtMode::Ft8, RATE, 2_900 + 50 * n + seed, &sent));
        let run = |depth, call: Option<&str>, before: bool| {
            let mut decoder = PeriodDecoder::new(FtMode::Ft8);
            decoder.set_depth(depth);
            decoder.expect(&Expected {
                mine: call.map(Into::into),
                other: Some("K1ABD".into()),
                contest: None,
            });
            if before {
                decoder.set_start(Some(0));
                decoder.decode(&audio[0], RATE, &mut CallBook::default());
            }
            decoder.set_start(Some(30_000));
            let found = decoder.decode(&audio[1], RATE, &mut CallBook::default());
            for d in &found {
                assert_eq!(d.text, text);
                assert!(!d.focused);
                assert!(!d.assumed || call == Some("K1ABC"));
                assert!(!d.combined || before);
                assert!(depth != Depth::Fast || !(d.assumed || d.combined));
            }
            usize::from(!found.is_empty())
        };
        alone += run(Depth::Normal, None, false);
        both += run(Depth::Normal, None, true);
        mine += run(Depth::Normal, Some("K1ABC"), false);
        // Another operator reads no more of it.
        run(Depth::Normal, Some("W9XYZ"), true);
        fast += run(Depth::Fast, Some("K1ABC"), true);
    }
    assert!(
        both > alone && mine > alone && fast <= alone,
        "{alone} alone, {both} with the period before, {mine} for the operator, {fast} with fast"
    );
}
