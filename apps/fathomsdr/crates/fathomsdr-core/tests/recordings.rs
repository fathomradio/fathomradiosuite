//! Recording, block and fan-out checks with synthetic in-memory fixtures.

use std::io::{self, Read};

use fathomsdr_core::{
    decode, parse_utc, BlockReader, Datatype, Delivery, Fanout, Recording, StreamError,
};

const T0: i128 = 1_767_225_600_000_000_000; // 2026-01-01T00:00:00Z

fn meta(datatype: &str, rate: f64, captures: &str) -> String {
    format!(
        r#"{{"global": {{"core:datatype": "{datatype}", "core:sample_rate": {rate}, "core:version": "1.2.0"}},
            "captures": [{captures}], "annotations": []}}"#
    )
}

fn cu8(n: usize, value: u8) -> Vec<u8> {
    vec![value; n * 2]
}

#[test]
fn utc_times_need_a_zone_and_a_real_date() {
    assert_eq!(parse_utc("2026-01-01T00:00:00Z"), Some(T0));
    assert_eq!(parse_utc("2026-01-01T00:00:00.5Z"), Some(T0 + 500_000_000));
    assert_eq!(
        parse_utc("2026-01-01T00:00:00.1234567891Z"),
        Some(T0 + 123_456_789)
    );
    assert_eq!(parse_utc("2025-12-31T19:00:00-05:00"), Some(T0));
    assert_eq!(parse_utc("2026-01-01T01:30:00+01:30"), Some(T0));
    assert_eq!(
        parse_utc("2000-02-29T12:00:00Z"),
        Some(951_825_600_000_000_000)
    );
    assert_eq!(parse_utc("1969-12-31T23:59:59Z"), Some(-1_000_000_000));
    for bad in [
        "2026-01-01T00:00:00",
        "2026-01-01 00:00:00Z",
        "2026-02-29T00:00:00Z",
        "2026-13-01T00:00:00Z",
        "2026-01-01T24:00:00Z",
        "2026-01-01T00:00:00.Z",
        "2026-01-01T00:00:00+0100",
        "2026-01-01T00:00:00Zjunk",
        "",
    ] {
        assert_eq!(parse_utc(bad), None, "{bad}");
    }
}

#[test]
fn metadata_is_validated() {
    let ok = Recording::from_sigmf_meta(&meta(
        "ci16_le",
        2.4e6,
        r#"{"core:sample_start": 0, "core:frequency": 1.0e8, "core:datetime": "2026-01-01T00:00:00Z", "fathom:gain_db": 33.8}"#,
    ))
    .unwrap();
    assert_eq!(ok.datatype, Datatype::Ci16Le);
    assert_eq!(ok.sample_rate, 2.4e6);
    assert_eq!(ok.segments[0].frequency_hz, Some(1.0e8));
    assert_eq!(ok.segments[0].utc_ns, Some(T0));
    assert_eq!(ok.segments[0].gain_db, Some(33.8));

    let start = r#"{"core:sample_start": 0}"#;
    for (text, reason) in [
        (meta("rf32_le", 1.0, start), "real-valued"),
        (meta("cu16_le", 1.0, start), "unsupported"),
        (meta("cu8", 0.0, start), "sample_rate"),
        (meta("cu8", -1.0, start), "sample_rate"),
        (meta("cu8", 1.0, ""), "empty"),
        (
            meta("cu8", 1.0, r#"{"core:sample_start": 5}"#),
            "start at sample 0",
        ),
        (
            meta(
                "cu8",
                1.0,
                r#"{"core:sample_start": 0}, {"core:sample_start": 0}"#,
            ),
            "increasing",
        ),
        (
            meta(
                "cu8",
                1.0,
                r#"{"core:sample_start": 0, "core:datetime": "2026-01-01T00:00:00"}"#,
            ),
            "ISO 8601",
        ),
        (
            meta(
                "cu8",
                1.0,
                r#"{"core:sample_start": 0, "core:frequency": "7 MHz"}"#,
            ),
            "frequency",
        ),
        (
            meta(
                "cu8",
                1.0,
                r#"{"core:sample_start": 0, "fathom:discontinuity": "yes"}"#,
            ),
            "discontinuity",
        ),
        (r#"{"captures": []}"#.to_owned(), "global"),
        ("not json".to_owned(), "expected"),
    ] {
        let err = Recording::from_sigmf_meta(&text).unwrap_err().to_string();
        assert!(err.contains(reason), "{err} should mention {reason}");
    }
}

#[test]
fn decoding_scales_and_counts_clipping() {
    let (s, clipped) = decode(Datatype::Cu8, &[127, 128, 0, 255, 200, 64]);
    assert_eq!(clipped, 1);
    assert!((s[0][0] + 0.5 / 127.5).abs() < 1e-6 && (s[0][1] - 0.5 / 127.5).abs() < 1e-6);
    assert_eq!(s[1], [-1.0, 1.0]);

    let (s, clipped) = decode(Datatype::Ci8, &[0x80, 0x00, 0x40, 0xC0]);
    assert_eq!(clipped, 1);
    assert_eq!(s, vec![[-1.0, 0.0], [0.5, -0.5]]);

    let le = [0x00, 0x40, 0xFF, 0x7F];
    let be = [0x40, 0x00, 0x7F, 0xFF];
    let (a, ca) = decode(Datatype::Ci16Le, &le);
    let (b, cb) = decode(Datatype::Ci16Be, &be);
    assert_eq!(a, b);
    assert_eq!((ca, cb), (1, 1));
    assert_eq!(a[0][0], 0.5);

    let mut f = Vec::new();
    for v in [0.25f32, -0.5, 1.0, 0.0] {
        f.extend_from_slice(&v.to_le_bytes());
    }
    let (s, clipped) = decode(Datatype::Cf32Le, &f);
    assert_eq!(s, vec![[0.25, -0.5], [1.0, 0.0]]);
    assert_eq!(clipped, 1);
    let fb: Vec<u8> = f.chunks(4).flat_map(|c| [c[3], c[2], c[1], c[0]]).collect();
    assert_eq!(decode(Datatype::Cf32Be, &fb).0, s);
}

#[test]
fn i_comes_before_q_so_positive_tones_rotate_forward() {
    // e^{+jωn}: I = cos, Q = sin. The phase must advance by ω each sample.
    let mut bytes = Vec::new();
    for n in 0..32 {
        let ph = std::f64::consts::TAU * f64::from(n) / 8.0;
        for v in [ph.cos(), ph.sin()] {
            bytes.extend_from_slice(&((v * 0.5) as f32).to_le_bytes());
        }
    }
    let (s, _) = decode(Datatype::Cf32Le, &bytes);
    for w in s.windows(2) {
        let [a, b] = [w[0], w[1]];
        // Imaginary part of b · conj(a) has the sign of the rotation.
        let cross = b[1] * a[0] - b[0] * a[1];
        let dot = b[0] * a[0] + b[1] * a[1];
        let step = f64::from(cross.atan2(dot));
        assert!((step - std::f64::consts::TAU / 8.0).abs() < 1e-4, "{step}");
    }
}

fn two_segments(second_time: &str, extra: &str) -> Recording {
    Recording::from_sigmf_meta(&meta(
        "cu8",
        1000.0,
        &format!(
            r#"{{"core:sample_start": 0, "core:frequency": 7.0e6, "core:datetime": "2026-01-01T00:00:00Z"}},
               {{"core:sample_start": 10, "core:frequency": 7.1e6, "core:datetime": "{second_time}"{extra}}}"#
        ),
    ))
    .unwrap()
}

#[test]
fn blocks_stop_at_retunes_and_carry_time() {
    let recording = two_segments("2026-01-01T00:00:05Z", "");
    let mut data = cu8(10, 128);
    data.extend(cu8(6, 255));
    let blocks: Vec<_> = BlockReader::new(recording, data.as_slice(), 4)
        .collect::<Result<_, _>>()
        .unwrap();
    let shape: Vec<_> = blocks
        .iter()
        .map(|b| (b.epoch, b.start_sample, b.samples.len(), b.discontinuity))
        .collect();
    assert_eq!(
        shape,
        vec![
            (0, 0, 4, true),
            (0, 4, 4, false),
            (0, 8, 2, false),
            (1, 10, 4, true),
            (1, 14, 2, false),
        ]
    );
    assert_eq!(blocks[1].utc_ns, Some(T0 + 4_000_000));
    assert_eq!(blocks[3].utc_ns, Some(T0 + 5_000_000_000));
    assert_eq!(blocks[4].utc_ns, Some(T0 + 5_004_000_000));
    assert_eq!(blocks[2].center_hz, Some(7.0e6));
    assert_eq!(blocks[3].center_hz, Some(7.1e6));
    assert_eq!(blocks.iter().map(|b| b.clipped).sum::<usize>(), 6);
    assert_eq!(blocks[2].clipped, 0);
}

#[test]
fn a_seamless_retune_is_a_new_epoch_without_a_gap() {
    // 10 samples at 1 kHz is 10 ms, so the second anchor continues the first.
    let recording = two_segments("2026-01-01T00:00:00.010Z", "");
    assert!(!recording.starts_discontinuity(1));
    let marked = two_segments(
        "2026-01-01T00:00:00.010Z",
        r#", "fathom:discontinuity": true"#,
    );
    assert!(marked.starts_discontinuity(1));
    // A missing time cannot prove continuity.
    let untimed = Recording::from_sigmf_meta(&meta(
        "cu8",
        1000.0,
        r#"{"core:sample_start": 0}, {"core:sample_start": 10}"#,
    ))
    .unwrap();
    assert!(untimed.starts_discontinuity(1));

    let blocks: Vec<_> = BlockReader::new(recording, cu8(12, 128).as_slice(), 100)
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[1].epoch, 1);
    assert!(!blocks[1].discontinuity);
}

#[test]
fn short_data_is_reported() {
    let recording = two_segments("2026-01-01T00:00:05Z", "");
    let mut data = cu8(4, 128);
    data.push(1);
    let results: Vec<_> = BlockReader::new(recording.clone(), data.as_slice(), 100).collect();
    assert!(matches!(
        results.last(),
        Some(Err(StreamError::Truncated { trailing_bytes: 1 }))
    ));

    let results: Vec<_> = BlockReader::new(recording, cu8(10, 128).as_slice(), 100).collect();
    assert_eq!(results.len(), 2);
    assert!(matches!(
        results[1],
        Err(StreamError::MissingSegment {
            epoch: 1,
            sample_start: 10
        })
    ));
}

/// A source that delivers some bytes and then reports the device gone.
struct Removed {
    left: usize,
}

impl Read for Removed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "device removed",
            ));
        }
        let n = buf.len().min(self.left);
        buf[..n].fill(128);
        self.left -= n;
        Ok(n)
    }
}

#[test]
fn source_removal_ends_the_stream_with_an_error() {
    let recording =
        Recording::from_sigmf_meta(&meta("cu8", 1000.0, r#"{"core:sample_start": 0}"#)).unwrap();
    let mut reader = BlockReader::new(recording, Removed { left: 16 }, 4);
    assert_eq!(reader.next().unwrap().unwrap().samples.len(), 4);
    assert_eq!(reader.next().unwrap().unwrap().samples.len(), 4);
    match reader.next() {
        Some(Err(StreamError::Source(err))) => assert_eq!(err.kind(), io::ErrorKind::NotConnected),
        other => panic!("expected removal, got {other:?}"),
    }
    assert!(reader.next().is_none(), "nothing after removal");
}

#[test]
fn a_stalled_subscriber_drops_only_its_own_blocks() {
    let recording =
        Recording::from_sigmf_meta(&meta("cu8", 1000.0, r#"{"core:sample_start": 0}"#)).unwrap();
    let blocks: Vec<_> = BlockReader::new(recording, cu8(20, 128).as_slice(), 4)
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(blocks.len(), 5);

    let mut fanout = Fanout::new();
    let viewer = fanout.subscribe(8);
    let stalled = fanout.subscribe(2);
    for block in blocks {
        fanout.publish(block);
    }
    fanout.end("recording finished");
    fanout.publish(
        BlockReader::new(
            Recording::from_sigmf_meta(&meta("cu8", 1.0, r#"{"core:sample_start": 0}"#)).unwrap(),
            cu8(1, 128).as_slice(),
            1,
        )
        .next()
        .unwrap()
        .unwrap(),
    );

    let mut starts = Vec::new();
    while let Some(Delivery::Block(b)) = fanout.next(viewer) {
        starts.push(b.start_sample);
    }
    assert_eq!(starts, vec![0, 4, 8, 12, 16], "the viewer saw everything");

    assert_eq!(
        fanout.next(stalled),
        Some(Delivery::Gap {
            blocks: 3,
            samples: 12
        })
    );
    let kept: Vec<_> = std::iter::from_fn(|| match fanout.next(stalled) {
        Some(Delivery::Block(b)) => Some(b.start_sample),
        _ => None,
    })
    .collect();
    assert_eq!(kept, vec![12, 16]);
    assert_eq!(fanout.next(stalled), None, "Ended was reported once");

    let late = fanout.subscribe(4);
    assert_eq!(
        fanout.next(late),
        Some(Delivery::Ended("recording finished".into()))
    );
    fanout.unsubscribe(late);
    assert_eq!(fanout.subscribers(), 2);
    assert_eq!(fanout.next(late), None);
}
