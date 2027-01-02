//! The committed receive fixture, `tests/data/aprs-sample.kiss`, is built
//! here from fictional frames (`N0CALL`, grid `FN31`). Regenerate it with
//! `UPDATE_FIXTURES=1 cargo test -p fathomdigital-modes --test packet_fixture`.

use fathomdigital_modes::packet::{kiss, Aprs, Frame, Message, Receiver};

const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/aprs-sample.kiss");

fn ui(source: &str, path: &[&str], info: &[u8]) -> Vec<u8> {
    ui_to(source, "APZ001", path, info)
}

fn ui_to(source: &str, dest: &str, path: &[&str], info: &[u8]) -> Vec<u8> {
    let frame = Frame::ui(source, dest, path, info).unwrap();
    kiss::encode(0, kiss::DATA, &frame.encode())
}

/// y and x of a compressed position, in base 91.
fn compressed(lat: f64, lon: f64) -> String {
    let enc = |mut v: u32| {
        let mut out = [0u8; 4];
        for slot in out.iter_mut().rev() {
            *slot = (v % 91) as u8 + 33;
            v /= 91;
        }
        String::from_utf8(out.to_vec()).unwrap()
    };
    let y = ((90.0 - lat) * 380_926.0_f64).round() as u32;
    let x = ((180.0 + lon) * 190_463.0_f64).round() as u32;
    format!("{}{}", enc(y), enc(x))
}

fn build() -> Vec<u8> {
    let mut out = b"noise before the first frame".to_vec();
    out.extend(kiss::encode(0, 1, &[50])); // TXDELAY parameter, ignored
    out.extend(ui(
        "N0CALL-9",
        &["WIDE1-1", "WIDE2-1"],
        b"!4130.00N/07300.00W>mobile in FN31",
    ));
    out.extend(ui(
        "N0CALL-9",
        &["WIDE1-1*", "WIDE2-1"],
        b"!4130.00N/07300.00W>mobile in FN31",
    ));
    out.extend(ui(
        "N0CALL-7",
        &[],
        b"@171944z4130.  N/07300.  W-home, two digits blanked",
    ));
    out.extend(ui(
        "N0CALL-3",
        &["WIDE2-2"],
        format!("=/{}>  Tcompressed", compressed(41.75, -72.5)).as_bytes(),
    ));
    out.extend(ui("N0CALL-1", &[], b">171945zmonitoring the local net"));
    out.extend(ui("N0CALL-1", &[], b":N0CALL-9 :hello from the hill{12"));
    out.extend(ui("N0CALL-9", &[], b":N0CALL-1 :ack12"));
    // Mic-E: 41 34.50N 072 45.75W, En Route, 36 kn, course 270.
    out.extend(ui_to(
        "N0CALL-5",
        "TQ3T5P",
        &[],
        b"`dIgoZb>/mobile on the net",
    ));
    out.extend(kiss::encode(0, kiss::DATA, &[0x9C, 0x60])); // cut short
    out
}

#[test]
fn the_committed_fixture_matches_its_builder() {
    let bytes = build();
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        std::fs::write(PATH, &bytes).unwrap();
    }
    assert_eq!(
        std::fs::read(PATH).unwrap(),
        bytes,
        "regenerate the fixture"
    );
}

#[test]
fn the_fixture_decodes_as_documented() {
    let out = Receiver::new().push(&std::fs::read(PATH).unwrap(), 0);
    assert_eq!(out.len(), 9);
    assert!(out[8].is_err(), "the cut-short frame");
    let reports: Vec<_> = out[..8].iter().map(|r| r.as_ref().unwrap()).collect();
    assert_eq!(
        reports.iter().map(|r| r.duplicate).collect::<Vec<_>>(),
        [false, true, false, false, false, false, false, false]
    );
    let Some(Ok(Aprs::Position(p))) = &reports[3].aprs else {
        panic!("{:?}", reports[3]);
    };
    assert!((p.lat - 41.75).abs() < 1e-5 && (p.lon + 72.5).abs() < 1e-5);
    assert!(matches!(
        reports[6].aprs,
        Some(Ok(Aprs::Message(Message::Ack { .. })))
    ));
}
