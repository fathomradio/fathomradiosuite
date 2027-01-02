//! The recording in `tests/vectors` is made here, from a voice that nobody
//! has: vowels at a pitch that goes up and down.
//!
//! To make it again:
//! `cargo test -p fathomdigital-modes --release golden_recording -- --ignored`

use std::f32::consts::{PI, TAU};
use std::path::PathBuf;

use super::hear::Ear;
use super::send::{self, Encoder};
use super::signal::Carriers;
use super::*;

const BANDS: usize = 18;
/// Where the bands of the features are, in units of 200 Hz.
const EDGES: [f32; BANDS] = [
    0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 28.0, 34.0,
    40.0,
];
const SECONDS: usize = 6;
const VOWELS: [[f32; 3]; 4] = [
    [730.0, 1_090.0, 2_440.0],
    [270.0, 2_290.0, 3_010.0],
    [300.0, 870.0, 2_240.0],
    [530.0, 1_840.0, 2_480.0],
];

fn pitch_hz(step: usize) -> f32 {
    130.0 + 25.0 * (TAU * step as f32 / 170.0).sin()
}

/// Logarithms of the power in each band.
fn bands(step: usize) -> [f32; BANDS] {
    let (vowel, within) = (VOWELS[step / 40 % 4], step % 40);
    let loud = (within.min(39 - within) as f32 / 8.0).min(1.0);
    EDGES.map(|edge| {
        let hz = 200.0 * edge;
        let near = |formant: &f32| (-((hz - formant) / 260.0).powi(2) / 2.0).exp();
        let formants: f32 = vowel.iter().map(near).fold(0.0, f32::max);
        -1.0 + loud * (3.0 + 2.0 * formants - hz / 3_000.0)
    })
}

fn features(step: usize) -> Features {
    let bands = bands(step);
    let mut features = [0.0; 20];
    for (i, f) in features[..BANDS].iter_mut().enumerate() {
        let wave = |j: usize| ((j as f32 + 0.5) * i as f32 * PI / BANDS as f32).cos();
        let sum: f32 = bands.iter().enumerate().map(|(j, b)| b * wave(j)).sum();
        *f = sum
            * if i == 0 {
                1.0 / 18.0_f32.sqrt()
            } else {
                1.0 / 3.0
            };
    }
    features[0] -= 4.0;
    let period = SPEECH_HZ as f32 / pitch_hz(step);
    features[PITCH] = (256.0 / period).log2() - 1.5;
    features[19] = 0.4;
    features
}

fn file(end: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/freedv.{end}"))
}

/// The recording, from -1 to 1.
fn recording() -> Vec<f32> {
    let mut wav = hound::WavReader::open(file("wav")).unwrap();
    assert_eq!(wav.spec().sample_rate, RATE_HZ);
    let samples = wav.samples::<i16>();
    let samples: Vec<f32> = samples.map(|s| f32::from(s.unwrap()) / 32_768.0).collect();
    assert_eq!(example(), (samples.clone(), SampleRate::HZ_8K));
    samples
}

/// What a receiver decodes: the features, whether the over was finished, and
/// the receiver as it was at the end of the speech.
struct Received {
    features: Vec<Features>,
    finished: Option<bool>,
    off_hz: f32,
    snr_db: f32,
    ppm: f32,
    starts: usize,
}

fn receive(samples: &[f32]) -> Received {
    let mut weights = Weights::read(WEIGHTS).unwrap();
    let mut finder = Finder::new(&mut weights);
    let mut decoder = Decoder::new(&mut weights);
    let mut waiting = Band::new().run(samples);
    let mut result = Received {
        features: Vec::new(),
        finished: None,
        off_hz: 0.0,
        snr_db: 0.0,
        ppm: 0.0,
        starts: 0,
    };
    while waiting.len() >= finder.wanted() {
        let symbol: Vec<Complex32> = waiting.drain(..finder.wanted()).collect();
        match finder.run(&symbol) {
            None => {}
            Some(Heard::Start) => result.starts += 1,
            Some(Heard::Frame(numbers)) => {
                result.features.extend(decoder.run(&numbers));
                result.off_hz = finder.off_hz();
                result.snr_db = finder.snr_db();
                result.ppm = finder.clock_ppm();
            }
            Some(Heard::End) => result.finished = Some(true),
            Some(Heard::Lost) => result.finished = Some(false),
        }
    }
    result
}

/// The measure that the networks were trained with, against what was sent,
/// from the step where it fits best. Also that step.
fn loss(got: &[Features]) -> (f32, usize) {
    let sent: Vec<Features> = (0..100 * SECONDS).map(features).collect();
    loss_from(&sent, got)
}

fn loss_from(sent: &[Features], got: &[Features]) -> (f32, usize) {
    let one = |sent: &Features, got: &Features| -> f32 {
        let shape: f32 = (0..BANDS).map(|i| (got[i] - sent[i]).powi(2)).sum::<f32>() / 18.0;
        let weight = (sent[19] + 0.5).max(0.0).powi(2);
        let pitch = 2.0 * (got[PITCH] - sent[PITCH]).abs() * 3.0 * (10.0 / 18.0) * weight;
        shape + pitch + (got[19] - sent[19]).powi(2) / 18.0
    };
    // Half a second to settle, and nothing from the end.
    let got = &got[50..got.len() - 20];
    (0..sent.len() - got.len())
        .map(|at| {
            let all = sent[at..].iter().zip(got).map(|(s, g)| one(s, g));
            (all.sum::<f32>() / got.len() as f32, at)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
}

/// Numbers that are different every time, but the same in every test.
struct Chance(u64);

impl Chance {
    fn uniform(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1_u64 << 24) as f32
    }

    fn normal(&mut self) -> f32 {
        let size = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        size * (TAU * self.uniform()).cos()
    }
}

/// With noise for a ratio in 3 kHz.
fn noisy(samples: &[f32], snr_db: f32, seed: u64) -> Vec<f32> {
    let there: Vec<f32> = samples.iter().copied().filter(|x| *x != 0.0).collect();
    let power = there.iter().map(|x| x * x).sum::<f32>() / there.len() as f32;
    let noise = (power * 10.0_f32.powf(-snr_db / 10.0) * 4_000.0 / 3_000.0).sqrt();
    let mut chance = Chance(seed);
    samples
        .iter()
        .map(|x| x + noise * chance.normal())
        .collect()
}

/// Moved in frequency, as by a receiver that is not quite on it.
fn moved(samples: &[f32], hz: f32) -> Vec<f32> {
    let turn = f64::from(hz) / f64::from(RATE_HZ);
    let analytic = Band::new().run(samples);
    let moved = analytic.iter().enumerate().map(|(n, x)| {
        let turns = (turn * n as f64).fract() as f32;
        2.0 * (x * Complex32::from_polar(1.0, TAU * turns)).re
    });
    moved.collect()
}

#[test]
#[ignore = "writes the golden recording"]
fn write_the_golden_recording() {
    let mut weights = Weights::read(send::WEIGHTS).unwrap();
    let mut encoder = Encoder::new(&mut weights);
    let carriers = Carriers::new();
    let steps: Vec<Features> = (0..100 * SECONDS).map(features).collect();
    let mut signal = vec![0.0; 4_000];
    for frame in steps.chunks_exact(STEPS) {
        signal.extend(carriers.frame(&encoder.run(frame)).iter().map(|x| x.re));
    }
    signal.extend(carriers.end().iter().map(|x| x.re));
    signal.extend([0.0; 4_000]);
    let most = signal.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE_HZ,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(file("wav"), spec).unwrap();
    for x in signal {
        wav.write_sample((x / most * 16_000.0).round() as i16)
            .unwrap();
    }
    wav.finalize().unwrap();
    std::fs::write(
        file("txt"),
        format!("{SECONDS} s of vowels, 130 Hz up and down by 25 Hz, then the end of the over\n"),
    )
    .unwrap();
}

#[test]
#[ignore = "prints how well it receives"]
fn measure() {
    let clean = recording();
    let show = |name: &str, samples: &[f32]| {
        let r = receive(samples);
        let (loss, at) = if r.features.len() > 100 {
            loss(&r.features)
        } else {
            (9.0, 0)
        };
        println!(
            "{name}: loss {loss:.3} from {at}, {} steps, {} starts, {:?}, {:.1} dB, {:+.1} Hz, {:+.0} ppm",
            r.features.len(), r.starts, r.finished, r.snr_db, r.off_hz, r.ppm
        );
    };
    show("clean", &clean);
    for snr in [20.0, 10.0, 5.0, 2.0, 0.0, -2.0, -4.0, -6.0] {
        show(&format!("{snr} dB"), &noisy(&clean, snr, 7));
    }
    for hz in [-80.0, -62.5, -45.0, -25.0, 25.0, 45.0, 62.5, 80.0] {
        show(&format!("{hz} Hz off"), &moved(&clean, hz));
    }
}

#[test]
fn the_golden_recording_gives_the_speech_that_was_sent() {
    let got = receive(&recording());
    let (loss, _) = loss(&got.features);
    assert!(loss < 0.07, "{loss}");
    assert_eq!((got.starts, got.finished), (1, Some(true)));
    assert!(got.off_hz.abs() < 1.0 && got.ppm.abs() < 10.0);
    assert!(got.snr_db > 14.0, "{}", got.snr_db);
}

#[test]
fn noise_makes_it_worse_little_by_little() {
    for (snr_db, most) in [(10.0, 0.09), (5.0, 0.13), (0.0, 0.21)] {
        let got = receive(&noisy(&recording(), snr_db, 11));
        let (loss, _) = loss(&got.features);
        assert!(loss < most, "{snr_db} dB: {loss}");
        assert_eq!((got.starts, got.finished), (1, Some(true)));
        assert!((got.snr_db - snr_db).abs() < 3.0, "{} {snr_db}", got.snr_db);
    }
}

#[test]
fn a_receiver_that_is_a_little_off_does_no_harm() {
    for hz in [-25.0, 25.0] {
        let got = receive(&moved(&recording(), hz));
        let (loss, _) = loss(&got.features);
        assert!(loss < 0.08, "{hz} Hz: {loss}");
        assert!((got.off_hz - hz).abs() < 1.5, "{} {hz}", got.off_hz);
    }
}

#[test]
fn a_carrier_off_is_told_and_not_taken_for_speech() {
    for (hz, off) in [(-62.5, -1), (62.5, 1)] {
        let mut receiver = VoiceReceiver::new();
        let rate = SampleRate::new(RATE_HZ).unwrap();
        let mut told = Vec::new();
        for piece in moved(&recording(), hz).chunks(800) {
            assert_eq!(receiver.push(piece, rate).unwrap(), []);
            told.extend(receiver.mistuned());
        }
        assert!(
            told.len() > 20 && told.iter().all(|t| *t == off),
            "{hz} {told:?}"
        );
    }
}

#[test]
fn a_sound_card_with_another_clock_is_followed() {
    for ppm in [-120_i32, 120] {
        // Twelve seconds, so that the place moves by more than ten samples.
        let twice = [recording(), recording()].concat();
        let step = 1.0 + f64::from(ppm) * 1e-6;
        let taken = (0..twice.len() - 2).map(|n| {
            let at = n as f64 * step;
            let (i, part) = (at as usize, at.fract() as f32);
            let next = twice.get(i + 1).copied().unwrap_or(0.0);
            twice.get(i).map_or(0.0, |x| x * (1.0 - part) + next * part)
        });
        let got = receive(&taken.collect::<Vec<_>>());
        assert_eq!((got.starts, got.finished), (2, Some(true)), "{ppm}");
        assert!((loss(&got.features[..550]).0) < 0.08, "{ppm}");
    }
}

#[test]
fn a_short_hole_is_got_over_and_a_long_one_ends_it() {
    let mut short = recording();
    short[20_000..24_000].fill(0.0);
    let got = receive(&noisy(&short, 20.0, 5));
    assert_eq!((got.starts, got.finished), (1, Some(true)));

    let mut long = recording();
    long.truncate(30_000);
    long.extend([0.0; 20_000]);
    let got = receive(&noisy(&long, 20.0, 5));
    assert_eq!((got.starts, got.finished), (1, Some(false)));
}

#[test]
fn noise_and_tones_are_no_speech() {
    let mut chance = Chance(3);
    let noise: Vec<f32> = (0..60 * 8_000).map(|_| 0.1 * chance.normal()).collect();
    assert_eq!(receive(&noise).starts, 0);
    let tone = |n: usize| (TAU * (n % 16) as f32 * 3.0 / 16.0).sin();
    let tones: Vec<f32> = (0..80_000).map(tone).collect();
    assert_eq!(receive(&tones).starts, 0);
}

#[test]
fn the_voice_says_what_the_features_say() {
    let mut voice = Voice::new(&mut Weights::read(WEIGHTS).unwrap());
    // One vowel after the other, held, at two pitches.
    for (vowel, pitch) in [(0, 110.0), (1, 180.0), (2, 110.0), (3, 180.0)] {
        voice.forget();
        let mut held = features(40 * vowel + 20);
        held[PITCH] = (256.0 * pitch / SPEECH_HZ as f32).log2() - 1.5;
        let speech: Vec<f32> = (0..60).flat_map(|_| voice.say(&held)).collect();
        assert_eq!(speech.len(), 60 * 160);
        let speech = &speech[3_200..];
        let power = |hz: f32| -> f32 {
            let turns = |n: usize| TAU * (hz * n as f32 / SPEECH_HZ as f32).fract();
            let sum: Complex32 = speech
                .iter()
                .enumerate()
                .map(|(n, x)| Complex32::from_polar(*x, -turns(n)))
                .sum();
            (sum.norm() / speech.len() as f32).max(1e-9).log10() * 20.0
        };
        // Strong at the harmonics of the pitch, weak between them.
        let around = |h: usize| {
            let on = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|d| power(pitch * h as f32 + d));
            on.into_iter().fold(f32::MIN, f32::max) - power(pitch * (h as f32 + 0.5))
        };
        let clear: f32 = (1..=6).map(around).sum::<f32>() / 6.0;
        assert!(clear > 12.0, "vowel {vowel} at {pitch} Hz: {clear}");
        // The shape of the spectrum is the one that was asked for.
        let harmonics = |from: f32, to: f32| -> f32 {
            let all = (1..70)
                .map(|h| h as f32 * pitch)
                .filter(|hz| (from..to).contains(hz));
            all.map(|hz| 10.0_f32.powf(power(hz) / 10.0)).sum::<f32>()
        };
        let [first, ..] = VOWELS[vowel];
        let strong = harmonics((first - 250.0).max(50.0), first + 250.0);
        assert!(strong > 10.0 * harmonics(4_000.0, 6_000.0), "vowel {vowel}");
    }
}

#[test]
fn speech_comes_out_at_any_rate_and_in_pieces_of_any_size() {
    let mut sizes = Vec::new();
    for hz in [48_000, 44_100] {
        let sound = Rate::new(RATE_HZ, hz).run(&recording());
        let mut receiver = VoiceReceiver::new();
        assert_eq!(receiver.signal(), None);
        let mut events = Vec::new();
        let mut during = 0;
        for piece in sound.chunks(4_096) {
            events.extend(receiver.push(piece, SampleRate::new(hz).unwrap()).unwrap());
            during += usize::from(receiver.signal().is_some_and(|s| s.snr_db > 5.0));
        }
        assert!(during > 40);
        assert_eq!(receiver.finish(), []);
        assert_eq!(receiver.signal(), None);
        assert_eq!(events.first(), Some(&VoiceEvent::Started));
        assert_eq!(events.last(), Some(&VoiceEvent::Ended { finished: true }));
        let speech = events[1..events.len() - 1].iter().flat_map(|e| match e {
            VoiceEvent::Speech(speech) => speech.clone(),
            other => panic!("{other:?}"),
        });
        let speech: Vec<f32> = speech.collect();
        let most = speech.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        assert!(most > 0.05 && most <= 1.0, "{most}");
        sizes.push(speech.len());
    }
    // Between 5 and 6 s, as finding the signal takes a moment.
    assert!(
        sizes.iter().all(|s| (80_000..=96_000).contains(s)),
        "{sizes:?}"
    );
}

#[test]
fn bad_samples_and_slow_rates_do_no_harm() {
    let rate = SampleRate::new(RATE_HZ).unwrap();
    let mut receiver = VoiceReceiver::new();
    receiver
        .push(&[f32::NAN, f32::INFINITY, 1e30], rate)
        .unwrap();
    let events = receiver.push(&recording(), rate).unwrap();
    assert_eq!(events.last(), Some(&VoiceEvent::Ended { finished: true }));
    let slow = SampleRate::new(4_000).unwrap();
    assert!(receiver.push(&[0.0], slow).is_err());
}

#[test]
fn damaged_weights_are_refused() {
    for end in [0, 4, 100, WEIGHTS.len() - 1] {
        assert!(Weights::read(&WEIGHTS[..end]).is_none());
    }
    assert!(Weights::read(&[WEIGHTS, &[0]].concat()).is_none());
}

/// What the receiver says, as the speech of the next sender.
fn spoken() -> Vec<f32> {
    let mut receiver = VoiceReceiver::new();
    let events = receiver.push(&recording(), SampleRate::HZ_8K).unwrap();
    let speech = events.into_iter().filter_map(|e| match e {
        VoiceEvent::Speech(speech) => Some(speech),
        _ => None,
    });
    speech.flatten().collect()
}

#[test]
fn speech_that_is_sent_is_heard_the_same() {
    let speech = spoken();
    let mut ear = Ear::new(&mut Weights::read(send::WEIGHTS).unwrap());
    let sent: Vec<Features> = speech.chunks_exact(160).map(|s| ear.run(s)).collect();
    let hz = SampleRate::new(SPEECH_HZ).unwrap();
    let mut sender = VoiceSender::new(hz, SampleRate::HZ_8K);
    let mut signal = vec![0.0; 4_000];
    signal.extend(sender.push(&speech));
    signal.extend(sender.finish());
    assert!(signal.iter().all(|x| x.abs() < 1.0), "no peak is cut");
    assert!(signal.iter().any(|x| x.abs() > 0.6));
    signal.extend([0.0; 4_000]);
    let got = receive(&signal);
    assert_eq!((got.starts, got.finished), (1, Some(true)));
    let (loss, _) = loss_from(&sent, &got.features);
    assert!(loss < 0.12, "{loss}");
}

#[test]
fn the_size_of_the_pieces_makes_no_difference() {
    let speech = &spoken()[..32_000];
    let rate = SampleRate::HZ_48K;
    let over = |size: usize| {
        let mut sender = VoiceSender::new(SampleRate::new(SPEECH_HZ).unwrap(), rate);
        let mut signal: Vec<f32> = speech.chunks(size).flat_map(|s| sender.push(s)).collect();
        signal.extend(sender.finish());
        signal
    };
    let whole = over(speech.len());
    assert_eq!(whole, over(237));
    // 2 s of speech, and the end of the over.
    let seconds = whole.len() as f32 / rate.hz() as f32;
    assert!((2.1..2.3).contains(&seconds), "{seconds}");
}

/// Compare with the features that the published program writes for a
/// recording of speech at 16 kHz.
#[test]
#[ignore = "needs FREEDV_SPEECH, a WAV file, and FREEDV_FEATURES, from lpcnet_demo"]
fn the_features_are_those_of_the_published_program() {
    let path = |name: &str| std::env::var(name).unwrap();
    let mut wav = hound::WavReader::open(path("FREEDV_SPEECH")).unwrap();
    let samples = wav.samples::<i16>();
    let speech: Vec<f32> = samples.map(|s| f32::from(s.unwrap()) / 32_768.0).collect();
    let theirs: Vec<f32> = std::fs::read(path("FREEDV_FEATURES"))
        .unwrap()
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let mut ear = Ear::new(&mut Weights::read(send::WEIGHTS).unwrap());
    let mut off = [0.0_f32; 20];
    let steps = speech.chunks_exact(160).zip(theirs.chunks_exact(36));
    let count = steps.len() as f32;
    for (step, theirs) in steps {
        for (off, (a, b)) in off.iter_mut().zip(ear.run(step).iter().zip(theirs)) {
            *off += (a - b).abs() / count;
        }
    }
    assert!(off[..BANDS].iter().all(|off| *off < 0.001), "{off:?}");
    assert!(off[PITCH..].iter().all(|off| *off < 0.02), "{off:?}");
}
