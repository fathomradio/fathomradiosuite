//! Golden recordings of slow-scan pictures: the header and first lines of one
//! mode from each family, at 8 kHz. Whole pictures are sent and received in
//! the tests beside the receiver.
//!
//! `cargo test -p fathomdigital-modes --test sstv -- --ignored` writes them.

use std::path::PathBuf;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::sstv::{encode, test_picture, PictureEvent, SstvMode, SstvReceiver};

const RATE: SampleRate = SampleRate::HZ_8K;
/// Enough for some lines of the picture.
fn seconds(mode: SstvMode) -> usize {
    match mode {
        SstvMode::Fax480 => 13,
        _ => 6,
    }
}
const FAMILIES: [SstvMode; 11] = [
    SstvMode::Martin2,
    SstvMode::Scottie2,
    SstvMode::Robot36,
    SstvMode::Pd50,
    SstvMode::P3,
    SstvMode::Wraase180,
    SstvMode::Robot24,
    SstvMode::Wraase120,
    SstvMode::Mp73,
    SstvMode::Mr73,
    SstvMode::Fax480,
];

fn file(mode: SstvMode, end: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(format!("sstv-{}.{end}", mode.id()))
}

fn sound(mode: SstvMode) -> Vec<i16> {
    let mut pcm = Vec::new();
    encode(mode, &test_picture(mode), RATE, &mut pcm).unwrap();
    pcm.truncate(seconds(mode) * RATE.hz() as usize);
    pcm.iter().map(|s| (16_384.0 * s).round() as i16).collect()
}

fn about(mode: SstvMode) -> String {
    let (width, height) = mode.size();
    format!(
        "{}, {width} by {height}, the first {} s of the test picture\n",
        mode.name(),
        seconds(mode)
    )
}

#[test]
#[ignore = "writes the golden recordings"]
fn write_golden_recordings() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    for mode in FAMILIES {
        let mut wav = hound::WavWriter::create(file(mode, "wav"), spec).unwrap();
        sound(mode)
            .into_iter()
            .for_each(|s| wav.write_sample(s).unwrap());
        wav.finalize().unwrap();
        std::fs::write(file(mode, "txt"), about(mode)).unwrap();
    }
}

#[test]
fn golden_recordings_read_as_they_were_sent() {
    for mode in FAMILIES {
        let kept: Vec<i16> = hound::WavReader::open(file(mode, "wav"))
            .unwrap()
            .samples()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            std::fs::read_to_string(file(mode, "txt")).unwrap(),
            about(mode)
        );
        // Another computer may round its sines another way.
        let now = sound(mode);
        assert_eq!(kept.len(), now.len());
        assert!(
            kept.iter().zip(&now).all(|(a, b)| a.abs_diff(*b) <= 1),
            "{}",
            mode.name()
        );

        let pcm: Vec<f32> = kept.iter().map(|s| f32::from(*s) / 32_768.0).collect();
        let mut receiver = SstvReceiver::new();
        let mut events = Vec::new();
        receiver.push(&pcm, RATE, &mut events).unwrap();
        receiver.reset(&mut events);
        let started = events.iter().any(
            |e| matches!(e, PictureEvent::Started { mode: m, header: true, .. } if *m == mode),
        );
        assert!(started, "{}", mode.name());
        let done = events.iter().find_map(|e| match e {
            PictureEvent::Done { picture, rows, .. } => Some((picture, *rows)),
            _ => None,
        });
        let (picture, rows) = done.unwrap_or_else(|| panic!("{} gave nothing", mode.name()));
        assert!(rows >= 5, "{}: {rows} rows", mode.name());
        let sent = test_picture(mode);
        let count = rows * picture.width * 3;
        let sum: u64 = picture.rgb[..count]
            .iter()
            .zip(&sent.rgb)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        let error = sum as f64 / count as f64;
        assert!(error < 16.0, "{}: {error:.1}", mode.name());
        println!("{}: {rows} rows, off by {error:.1}", mode.name());
    }
}
