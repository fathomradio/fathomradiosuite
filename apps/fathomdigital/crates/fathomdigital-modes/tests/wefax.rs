//! Golden recording of a small weather chart, at 6 kHz.
//!
//! `cargo test -p fathomdigital-modes --test wefax -- --ignored` writes it.

use std::path::PathBuf;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::wefax::{
    simulate, test_chart, Chart, Density, End, FaxEvent, FaxReceiver, Sending,
};

const ROWS: usize = 24;
const SENDING: Sending = Sending {
    density: Density::Ioc288,
    lpm: 240,
    half: false,
    narrow: false,
};

fn rate() -> SampleRate {
    SampleRate::new(6_000).unwrap()
}

fn file(end: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/wefax.{end}"))
}

fn chart() -> Chart {
    test_chart(SENDING.density, ROWS)
}

/// Without most of the black after the stop tone.
fn sound() -> Vec<i16> {
    let mut pcm = Vec::new();
    simulate(&chart(), SENDING, rate(), &mut pcm);
    pcm.truncate(pcm.len() - 9 * rate().hz() as usize);
    pcm.iter().map(|s| (32_767.0 * s).round() as i16).collect()
}

fn about() -> String {
    format!("{ROWS} rows of the test chart, IOC 288, 240 lines a minute\n")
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
    std::fs::write(file("txt"), about()).unwrap();
}

#[test]
fn the_golden_recording_gives_its_chart() {
    let kept: Vec<i16> = hound::WavReader::open(file("wav"))
        .unwrap()
        .samples()
        .map(Result::unwrap)
        .collect();
    assert_eq!(std::fs::read_to_string(file("txt")).unwrap(), about());
    let now = sound();
    assert_eq!(kept.len(), now.len());
    // Another computer may round its sines another way.
    assert!(kept.iter().zip(&now).all(|(a, b)| a.abs_diff(*b) <= 1));

    let pcm: Vec<f32> = kept.iter().map(|s| f32::from(*s) / 32_768.0).collect();
    let (mut events, mut gray, mut rows) = (Vec::new(), Vec::new(), None);
    FaxReceiver::new().push(&pcm, rate(), &mut events).unwrap();
    for event in events {
        match event {
            FaxEvent::Started { density, lpm, .. } => {
                assert_eq!((density, lpm), (SENDING.density, SENDING.lpm));
            }
            FaxEvent::Rows { gray: row, .. } => gray.extend(row),
            FaxEvent::Done {
                rows: count, end, ..
            } => {
                assert_eq!(end, End::Stop);
                rows = Some(count);
            }
            FaxEvent::Waiting => {}
        }
    }
    let rows = rows.expect("no chart");
    assert!(rows.abs_diff(ROWS) <= 1, "{rows}");
    let want = chart().gray;
    let count = (rows * SENDING.density.width()).min(want.len());
    let sum: u64 = gray[..count]
        .iter()
        .zip(&want)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    let error = sum as f64 / count as f64;
    assert!(error < 20.0, "{error}");
}
