//! Golden recording of a WWV minute, without the voice, at 4 kHz.
//!
//! `cargo test -p fathomdigital-modes --test wwv -- --ignored` writes it.

use std::path::PathBuf;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::wwv::{simulate, Lock, Notes, Station, TimeEvent, TimeReceiver};

/// 13:59:55 UTC on 5 February 2027. The hour tone is in it.
const START: i64 = 1_801_835_995;
const SECONDS: usize = 75;
const NOTES: Notes = Notes {
    ut1_tenths: 1,
    summer: false,
    leap: false,
};

fn rate() -> SampleRate {
    SampleRate::new(4_000).unwrap()
}

fn file(end: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/wwv.{end}"))
}

fn sound() -> Vec<i16> {
    let mut pcm = Vec::new();
    simulate(Station::Wwv, START, SECONDS, NOTES, rate(), &mut pcm);
    pcm.iter().map(|s| (32_767.0 * s).round() as i16).collect()
}

#[test]
#[ignore = "writes the golden recording"]
fn write_the_golden_recording() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate().hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(file("wav"), spec).unwrap();
    sound()
        .into_iter()
        .for_each(|s| wav.write_sample(s).unwrap());
    wav.finalize().unwrap();
    std::fs::write(
        file("txt"),
        format!("WWV from {START} s after 1970, UT1 +0.1 s, standard time, {SECONDS} s\n"),
    )
    .unwrap();
}

#[test]
fn the_golden_recording_gives_its_time() {
    let kept: Vec<i16> = hound::WavReader::open(file("wav"))
        .unwrap()
        .samples()
        .map(Result::unwrap)
        .collect();
    let now = sound();
    assert_eq!(kept.len(), now.len());
    // Another computer may round its sines another way.
    assert!(kept.iter().zip(&now).all(|(a, b)| a.abs_diff(*b) <= 1));

    let pcm: Vec<f32> = kept.iter().map(|s| f32::from(*s) / 32_768.0).collect();
    let mut events = Vec::new();
    TimeReceiver::new().push(&pcm, rate(), &mut events).unwrap();
    let Some(TimeEvent::Second(last)) = events.last() else {
        panic!("no seconds")
    };
    let Lock::Time { utc_ms, .. } = last.lock else {
        panic!("{last:?}")
    };
    let ended = START as f64 + SECONDS as f64;
    assert!((utc_ms as f64 / 1_000.0 + last.ago_s - ended).abs() < 0.003);
    assert_eq!((last.station, last.notes), (Station::Wwv, Some(NOTES)));
}
