//! Recording writer checks: everything written reads back through
//! `BlockReader` with the same samples, tuning, gain, time and gaps.

use fathomsdr_core::{
    decode, encode, format_utc, parse_utc, BlockReader, Datatype, Iq, Recording, RecordingWriter,
    Tuning,
};

const T0: i128 = 1_767_225_600_000_000_000; // 2026-01-01T00:00:00Z

const ALL: [Datatype; 6] = [
    Datatype::Cu8,
    Datatype::Ci8,
    Datatype::Ci16Le,
    Datatype::Ci16Be,
    Datatype::Cf32Le,
    Datatype::Cf32Be,
];

#[test]
fn utc_formatting_inverts_parsing() {
    assert_eq!(format_utc(T0).as_deref(), Some("2026-01-01T00:00:00Z"));
    assert_eq!(
        format_utc(T0 + 5_000_000).as_deref(),
        Some("2026-01-01T00:00:00.005000000Z")
    );
    assert_eq!(
        format_utc(-1).as_deref(),
        Some("1969-12-31T23:59:59.999999999Z")
    );
    for ns in [
        T0,
        T0 + 123_456_789,
        -1,
        0,
        951_825_600_000_000_000, // 2000-02-29T12:00:00Z
        4_107_542_399_999_999_999,
        parse_utc("0000-01-01T00:00:00Z").unwrap(),
        parse_utc("9999-12-31T23:59:59.999999999Z").unwrap(),
    ] {
        let text = format_utc(ns).unwrap();
        assert_eq!(parse_utc(&text), Some(ns), "{text}");
    }
    let year_10000 = parse_utc("9999-12-31T23:59:59Z").unwrap() + 1_000_000_000;
    assert_eq!(format_utc(year_10000), None);
    assert_eq!(
        format_utc(parse_utc("0000-01-01T00:00:00Z").unwrap() - 1),
        None
    );
}

#[test]
fn encoding_inverts_decoding_bit_for_bit() {
    // Every 8-bit code, and a spread of 16-bit codes including both limits
    // (an even count, so they pair into whole I/Q samples).
    let bytes8: Vec<u8> = (0..=255u8).flat_map(|b| [b, b.wrapping_mul(7)]).collect();
    let bytes16: Vec<u8> = (i16::MIN..=i16::MAX)
        .step_by(97)
        .chain([i16::MIN, -2, -1, 0, 1, i16::MAX])
        .flat_map(i16::to_le_bytes)
        .collect();
    let floats: Vec<u8> = [0.0f32, -0.0, 0.25, -0.999_999, 1.0, -1.5, 1e-30]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    for (datatype, bytes) in [
        (Datatype::Cu8, &bytes8),
        (Datatype::Ci8, &bytes8),
        (Datatype::Ci16Le, &bytes16),
        (Datatype::Ci16Be, &bytes16),
        (Datatype::Cf32Le, &floats[..floats.len() / 8 * 8].to_vec()),
        (Datatype::Cf32Be, &floats[..floats.len() / 8 * 8].to_vec()),
    ] {
        let (samples, _) = decode(datatype, bytes);
        let mut again = Vec::new();
        encode(datatype, &samples, &mut again);
        assert_eq!(&again, bytes, "{}", datatype.name());
    }
}

#[test]
fn values_beyond_full_scale_record_as_clipped() {
    let samples: Vec<Iq> = vec![[0.0, 0.0], [2.0, 0.0], [0.0, -3.0], [f32::NAN, 0.5]];
    for datatype in ALL {
        let mut bytes = Vec::new();
        encode(datatype, &samples, &mut bytes);
        assert_eq!(bytes.len(), samples.len() * datatype.sample_bytes());
        let (back, clipped) = decode(datatype, &bytes);
        assert_eq!(clipped, 2, "{}", datatype.name());
        assert!(back[3][0].abs() < 0.01, "NaN records as zero");
        assert!((back[3][1] - 0.5).abs() < 0.01);
    }
}

fn tone(n: usize, cycles_per_sample: f32, amplitude: f32) -> Vec<Iq> {
    (0..n)
        .map(|k| {
            let phase = std::f32::consts::TAU * cycles_per_sample * k as f32;
            [amplitude * phase.cos(), amplitude * phase.sin()]
        })
        .collect()
}

#[test]
fn a_recording_with_retunes_and_gaps_reads_back_unchanged() {
    let rate = 1000.0;
    let ms = 1_000_000;
    let mut writer = RecordingWriter::new(Datatype::Ci16Le, rate, Vec::new()).unwrap();
    let mut expected: Vec<Iq> = Vec::new();
    let mut write = |w: &mut RecordingWriter<Vec<u8>>, samples: Vec<Iq>| {
        w.write_iq(&samples).unwrap();
        let mut bytes = Vec::new();
        encode(Datatype::Ci16Le, &samples, &mut bytes);
        expected.extend(decode(Datatype::Ci16Le, &bytes).0);
    };
    let tuned = |f: f64, t: i128, g: f64| Tuning {
        frequency_hz: Some(f),
        utc_ns: Some(t),
        gain_db: Some(g),
    };

    // 0: 10 samples on 7.074 MHz.
    writer
        .begin_segment(tuned(7.074e6, T0, 20.0), false)
        .unwrap();
    write(&mut writer, tone(10, 0.125, 0.5));
    // 1: seamless retune 10 ms later. A clipped burst on the new frequency.
    writer
        .begin_segment(tuned(7.1e6, T0 + 10 * ms, 20.0), false)
        .unwrap();
    write(&mut writer, tone(6, -0.25, 1.5));
    // 2: gain change, still continuous.
    writer
        .begin_segment(tuned(7.1e6, T0 + 16 * ms, 10.0), false)
        .unwrap();
    write(&mut writer, tone(5, 0.1, 0.3));
    // 3: an overrun lost samples, but the clock anchor looks continuous.
    writer
        .begin_segment(tuned(7.1e6, T0 + 21 * ms, 10.0), true)
        .unwrap();
    write(&mut writer, tone(4, 0.1, 0.3));
    // 4: a restart two seconds later on 14.074 MHz with no gain reading.
    writer
        .begin_segment(
            Tuning {
                frequency_hz: Some(14.074e6),
                utc_ns: Some(T0 + 2_000 * ms),
                gain_db: None,
            },
            false,
        )
        .unwrap();
    write(&mut writer, tone(7, 0.0, 0.0));
    assert_eq!(writer.samples_written(), 32);

    let (data, recording) = writer.finish().unwrap();
    assert_eq!(data.len(), 32 * 4);
    let meta = recording.to_sigmf_meta().unwrap();
    let parsed = Recording::from_sigmf_meta(&meta).unwrap();
    assert_eq!(parsed, recording);
    let starts: Vec<u64> = parsed.segments.iter().map(|s| s.sample_start).collect();
    assert_eq!(starts, vec![0, 10, 16, 21, 25]);

    let blocks: Vec<_> = BlockReader::new(parsed, data.as_slice(), 4)
        .collect::<Result<_, _>>()
        .unwrap();
    let samples: Vec<Iq> = blocks.iter().flat_map(|b| b.samples.clone()).collect();
    assert_eq!(samples, expected);

    let firsts: Vec<_> = blocks
        .iter()
        .filter(|b| b.start_sample == 0 || b.start_sample == starts[b.epoch])
        .map(|b| (b.epoch, b.center_hz, b.gain_db, b.utc_ns, b.discontinuity))
        .collect();
    assert_eq!(
        firsts,
        vec![
            (0, Some(7.074e6), Some(20.0), Some(T0), true),
            (1, Some(7.1e6), Some(20.0), Some(T0 + 10 * ms), false),
            (2, Some(7.1e6), Some(10.0), Some(T0 + 16 * ms), false),
            (3, Some(7.1e6), Some(10.0), Some(T0 + 21 * ms), true),
            (4, Some(14.074e6), None, Some(T0 + 2_000 * ms), true),
        ]
    );
    let clipped: Vec<usize> = blocks.iter().map(|b| b.clipped).collect();
    assert_eq!(clipped.iter().sum::<usize>(), 6, "{clipped:?}");
    assert!(blocks
        .iter()
        .filter(|b| b.epoch != 1)
        .all(|b| b.clipped == 0));
}

#[test]
fn raw_device_bytes_are_kept_exactly() {
    let raw: Vec<u8> = (0..64u8).map(|b| b.wrapping_mul(37)).collect();
    let mut writer = RecordingWriter::new(Datatype::Cu8, 2.048e6, Vec::new()).unwrap();
    writer.begin_segment(Tuning::default(), false).unwrap();
    writer.write_raw(&raw).unwrap();
    assert!(writer.write_raw(&[1, 2, 3]).is_err(), "half a sample");
    assert_eq!(writer.samples_written(), 32);
    let (data, recording) = writer.finish().unwrap();
    assert_eq!(data, raw);
    let parsed = Recording::from_sigmf_meta(&recording.to_sigmf_meta().unwrap()).unwrap();
    assert_eq!(parsed, recording);
    assert_eq!(parsed.segments[0].frequency_hz, None);
    assert_eq!(parsed.segments[0].utc_ns, None);
}

#[test]
fn empty_segments_are_never_recorded() {
    let mut writer = RecordingWriter::new(Datatype::Cu8, 1000.0, Vec::new()).unwrap();
    assert!(writer.write_iq(&[[0.0, 0.0]]).is_err(), "no segment yet");

    writer.begin_segment(Tuning::default(), false).unwrap();
    writer.write_iq(&tone(3, 0.1, 0.5)).unwrap();
    // A loss, then an immediate retune before any samples: one segment that
    // keeps the loss.
    writer.begin_segment(Tuning::default(), true).unwrap();
    let retuned = Tuning {
        frequency_hz: Some(1.0e8),
        ..Tuning::default()
    };
    writer.begin_segment(retuned, false).unwrap();
    writer.write_iq(&tone(2, 0.1, 0.5)).unwrap();
    // A trailing segment with no samples is dropped.
    writer.begin_segment(Tuning::default(), false).unwrap();

    let (data, recording) = writer.finish().unwrap();
    assert_eq!(recording.segments.len(), 2);
    assert_eq!(recording.segments[1].sample_start, 3);
    assert_eq!(recording.segments[1].frequency_hz, Some(1.0e8));
    assert!(recording.segments[1].marked_discontinuity);
    let parsed = Recording::from_sigmf_meta(&recording.to_sigmf_meta().unwrap()).unwrap();
    let total: usize = BlockReader::new(parsed, data.as_slice(), 100)
        .map(|b| b.unwrap().samples.len())
        .sum();
    assert_eq!(total, 5);

    // Nothing written at all still gives readable metadata.
    let (_, empty) = RecordingWriter::new(Datatype::Cu8, 1000.0, Vec::new())
        .unwrap()
        .finish()
        .unwrap();
    let parsed = Recording::from_sigmf_meta(&empty.to_sigmf_meta().unwrap()).unwrap();
    assert_eq!(BlockReader::new(parsed, &[][..], 4).count(), 0);
}

#[test]
fn invalid_settings_are_refused() {
    assert!(RecordingWriter::new(Datatype::Cu8, 0.0, Vec::new()).is_err());
    assert!(RecordingWriter::new(Datatype::Cu8, f64::NAN, Vec::new()).is_err());
    let mut writer = RecordingWriter::new(Datatype::Cu8, 1000.0, Vec::new()).unwrap();
    for bad in [
        Tuning {
            frequency_hz: Some(-1.0),
            ..Tuning::default()
        },
        Tuning {
            gain_db: Some(f64::INFINITY),
            ..Tuning::default()
        },
        Tuning {
            utc_ns: Some(i128::MAX),
            ..Tuning::default()
        },
    ] {
        assert!(writer.begin_segment(bad, false).is_err(), "{bad:?}");
    }
    assert!(
        writer.write_iq(&[[0.0, 0.0]]).is_err(),
        "refused segments do not count"
    );
}

#[test]
fn the_example_metadata_survives_a_rewrite() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/two-captures.sigmf-meta"
    ))
    .unwrap();
    let recording = Recording::from_sigmf_meta(&text).unwrap();
    let rewritten = recording.to_sigmf_meta().unwrap();
    assert_eq!(Recording::from_sigmf_meta(&rewritten).unwrap(), recording);
}
