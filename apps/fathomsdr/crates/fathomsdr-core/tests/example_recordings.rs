//! The synthetic recording behind the README's `scan` example, rebuilt
//! from its description. Run with `FATHOMSDR_WRITE_EXAMPLES=1` to rewrite
//! the files after changing it.

use std::f64::consts::TAU;
use std::path::PathBuf;

use fathomsdr_core::{Datatype, Iq, RecordingWriter, Tuning};

const RATE: f64 = 24_000.0;
const SECONDS: f64 = 2.0;
const CENTER: f64 = 7_100_000.0;

fn example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

/// Noise of total power 1e-3 (about 3 LSB per component), and an AM
/// carrier at 7.106 MHz, 50% modulated by a 1 kHz tone, keyed on from 0.5
/// to 1.2 s.
fn samples() -> Vec<Iq> {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut uniform = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    };
    (0..(RATE * SECONDS) as usize)
        .map(|n| {
            let t = n as f64 / RATE;
            let r = (-2.0 * uniform().ln()).sqrt() * (1e-3f64 / 2.0).sqrt();
            let a = TAU * uniform();
            let (mut i, mut q) = (r * a.cos(), r * a.sin());
            if (0.5..1.2).contains(&t) {
                let envelope = 0.1 * (1.0 + 0.5 * (TAU * 1000.0 * t).cos());
                let phase = TAU * 6000.0 * t;
                i += envelope * phase.cos();
                q += envelope * phase.sin();
            }
            [i as f32, q as f32]
        })
        .collect()
}

fn build() -> (Vec<u8>, String) {
    let mut writer = RecordingWriter::new(Datatype::Ci8, RATE, Vec::new()).unwrap();
    writer
        .begin_segment(
            Tuning {
                frequency_hz: Some(CENTER),
                utc_ns: Some(1_767_225_600_000_000_000),
                gain_db: Some(20.0),
            },
            false,
        )
        .unwrap();
    writer.write_iq(&samples()).unwrap();
    let (data, recording) = writer.finish().unwrap();
    (data, recording.to_sigmf_meta().unwrap())
}

#[test]
fn the_scan_example_is_reproducible() {
    let (data, meta) = build();
    let (data_path, meta_path) = (
        example("scan-net.sigmf-data"),
        example("scan-net.sigmf-meta"),
    );
    if std::env::var_os("FATHOMSDR_WRITE_EXAMPLES").is_some() {
        std::fs::write(&data_path, &data).unwrap();
        std::fs::write(&meta_path, &meta).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&meta_path).unwrap(), meta);
    let stored = std::fs::read(&data_path).unwrap();
    assert_eq!(stored.len(), data.len());
    // Maths libraries may round a last digit differently, so allow one
    // step of the 8-bit samples.
    let worst = stored
        .iter()
        .zip(&data)
        .map(|(&a, &b)| (i16::from(a as i8) - i16::from(b as i8)).abs())
        .max()
        .unwrap();
    assert!(worst <= 1, "samples differ by {worst} steps");
}
