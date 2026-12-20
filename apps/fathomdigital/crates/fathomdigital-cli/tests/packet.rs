//! `fathomdigital packet` on the committed fixture and against a fake KISS
//! TNC on loopback. The monitor must never write to the TNC.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../fathomdigital-modes/tests/data/aprs-sample.kiss"
);

pub const EXPECTED: &str = "\
N0CALL-9>APZ001,WIDE1-1,WIDE2-1 position 41.50000 -73.00000 FN31mm ±9 m symbol /> \"mobile in FN31\"
N0CALL-9>APZ001,WIDE1-1*,WIDE2-1 position 41.50000 -73.00000 FN31mm ±9 m symbol /> \"mobile in FN31\" (duplicate)
N0CALL-7>APZ001 position 41.50833 -73.00833 FN31lm ±926 m symbol /- at 171944z \"home, two digits blanked\"
N0CALL-3>APZ001,WIDE2-2 position 41.75000 -72.50000 FN31sr ±0.3 m symbol /> \"compressed\"
N0CALL-1>APZ001 status \"monitoring the local net\"
N0CALL-1>APZ001 message to N0CALL-9 \"hello from the hill\" (id 12)
N0CALL-9>APZ001 ack to N0CALL-1 for 12
N0CALL-5>TQ3T5P Mic-E En Route position 41.57500 -72.76250 FN31on ±9 m symbol /> 36 kn course 270 \"mobile on the net\"
port 0: unreadable frame: address field is incomplete
frames 8, duplicates 1, unreadable 1, dropped 0
";

fn digital(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn the_fixture_prints_as_the_readme_shows() {
    let out = digital(&["packet", FIXTURE]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), EXPECTED);
    let readme =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md")).unwrap();
    assert!(
        readme.contains(EXPECTED),
        "README packet example is out of date"
    );
}

#[test]
fn a_kiss_tnc_is_read_and_never_written() {
    let tnc = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = tnc.local_addr().unwrap().to_string();
    let feeder = std::thread::spawn(move || {
        let (mut stream, _) = tnc.accept().unwrap();
        // Split the stream across writes, as a serial TNC would.
        for chunk in std::fs::read(FIXTURE).unwrap().chunks(37) {
            stream.write_all(chunk).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut written = Vec::new();
        stream.read_to_end(&mut written).unwrap();
        written
    });
    let out = digital(&["packet", "--kiss", &addr, "--seconds", "5"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with(&format!(
        "listening to the KISS TNC at {addr}; receive only\n"
    )));
    assert!(stdout.contains("ack to N0CALL-1 for 12"), "{stdout}");
    assert!(stdout.contains("the TNC closed the connection"));
    assert!(
        stdout.ends_with("frames 8, duplicates 1, unreadable 1, dropped 0\n"),
        "{stdout}"
    );
    assert!(
        feeder.join().unwrap().is_empty(),
        "the monitor wrote to the TNC"
    );
}

#[test]
fn a_tnc_off_loopback_is_refused() {
    let out = digital(&["packet", "--kiss", "192.0.2.1:8001", "--seconds", "1"]);
    assert!(!out.status.success());
    assert!(!String::from_utf8_lossy(&out.stderr).is_empty());
}
