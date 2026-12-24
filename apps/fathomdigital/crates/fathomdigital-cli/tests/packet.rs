//! `fathomdigital packet` on the committed fixture and against a fake KISS
//! TNC on loopback. The monitor must never write to the TNC.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

use fathom_stream::{Block, Payload, StreamOffer, StreamServer};
use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::packet::audio::{PacketEncoder, PacketSpeed};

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
    let out = digital(&["packet", "--kiss", &addr, "--seconds", "5", "--detail"]);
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
    let timed = |line: &&str| line.starts_with("    20") && line.contains(" UTC, KISS, ");
    assert_eq!(stdout.lines().filter(timed).count(), 9, "{stdout}");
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

/// Positions from the fixture reach a 1.3 station client as map observations:
/// one per station, no duplicates, nothing for status or messages.
#[test]
fn positions_are_published_to_the_station_as_map_observations() {
    use fathom_ipc::{open, ConnectOptions, StationLink, SuiteEvent, SuitePeer};
    use std::time::Instant;

    let station = fathom_stationd::start_with(
        fathom_stationd::Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..fathom_stationd::Config::default()
        },
        None,
    )
    .unwrap();
    let StationLink::Live(mut map) = open(&ConnectOptions {
        addr: station.addr(),
        peer: SuitePeer::FathomLogger,
        version: "0.1.0".into(),
        client: "map".into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap() else {
        panic!("station did not answer");
    };

    let addr = station.addr().to_string();
    let out = digital(&["packet", FIXTURE, "--publish", &addr]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with(&format!(
        "publishing APRS positions to the station at {addr}\n"
    )));
    assert!(text.ends_with("published 4 map observations\n"), "{text}");

    let mut got = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while got.len() < 4 && Instant::now() < deadline {
        if let Some(SuiteEvent::MapObservation { observation }) =
            map.recv_timeout(Duration::from_millis(50)).unwrap()
        {
            got.push(observation);
        }
    }
    let ids: Vec<_> = got.iter().map(|o| o.event_id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "aprs:N0CALL-9",
            "aprs:N0CALL-7",
            "aprs:N0CALL-3",
            "aprs:N0CALL-5"
        ]
    );
    assert!(got
        .iter()
        .all(|o| o.layer == "aprs" && o.source == "fathomdigital" && o.problem().is_none()));
    let mic_e = &got[3];
    assert_eq!((mic_e.lat, mic_e.lon), (Some(41.575), Some(-72.7625)));
    // A file has no reception time, so none is claimed.
    assert_eq!(mic_e.utc_ms, None);
    assert_eq!(got[1].precision_km, Some(0.926));
}

/// Packet audio of the same beacon `count` times, `gap` seconds apart.
fn beacons(rate: SampleRate, count: usize, gap: usize) -> Vec<f32> {
    let mut encoder = PacketEncoder::new(PacketSpeed::Vhf1200);
    let mut pcm = Vec::new();
    for _ in 0..count {
        encoder
            .encode("N0CALL-9>APZ001:>on the hill", rate, &mut pcm)
            .unwrap();
        pcm.extend(std::iter::repeat_n(0.0, gap * rate.hz() as usize));
    }
    pcm
}

const BEACON: &str = "N0CALL-9>APZ001 status \"on the hill\"";

#[test]
fn a_recording_is_read_and_a_later_beacon_is_not_a_duplicate() {
    let dir = std::env::temp_dir().join(format!("fathomdigital-packet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, gap, tail) in [("near", 5, " (duplicate)"), ("far", 40, "")] {
        let file = dir.join(format!("{name}.WAV"));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(&file, spec).unwrap();
        for sample in beacons(SampleRate::HZ_8K, 2, gap) {
            wav.write_sample((sample * 32767.0) as i16).unwrap();
        }
        wav.finalize().unwrap();
        let out = digital(&["packet", file.to_str().unwrap()]);
        let printed = String::from_utf8(out.stdout).unwrap();
        assert!(
            printed.starts_with(&format!("{BEACON}\n{BEACON}{tail}\nframes 2")),
            "{name}: {printed}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn packet_audio_on_a_stream_is_read() {
    let offer = StreamOffer::new(Payload::Audio, 12_000);
    let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap();
    // Its name is looked up in the data folder of the user.
    let home = std::env::temp_dir().join(format!("fathomdigital-named-{}", std::process::id()));
    let named =
        fathom_stream::name_stream(&home.join("fathom/streams"), "Two metres", "test", &server)
            .unwrap();
    let mut addr = server.local_addr().to_string();
    let source = std::thread::spawn(move || {
        assert!(server.wait_for_clients(1, Duration::from_secs(5)));
        let mut at = 0;
        for values in beacons(SampleRate::HZ_12K, 1, 1).chunks(1200) {
            server
                .publish(Block {
                    epoch: 1,
                    start_sample: at,
                    center_hz: None,
                    utc_ns: None,
                    gain_db: None,
                    clipped: 0,
                    discontinuity: false,
                    payload: Payload::Audio,
                    values: values.to_vec(),
                })
                .unwrap();
            at += values.len() as u64;
            std::thread::sleep(Duration::from_millis(2));
        }
        server.end("done");
        server.drain(Duration::from_secs(5));
    });
    // Where the folder is depends on the system. This is Linux's way.
    if cfg!(target_os = "linux") {
        addr = "Two metres".into();
    }
    let by_name = |name: &str| {
        Command::new(env!("CARGO_BIN_EXE_fathomdigital-cli"))
            .args(["packet", "--audio", "--stream", name])
            .env("XDG_DATA_HOME", &home)
            .output()
            .unwrap()
    };
    let out = by_name(&addr);
    source.join().unwrap();
    let printed = String::from_utf8(out.stdout).unwrap();
    assert!(
        printed.starts_with(&format!("{BEACON}\nframes 1")),
        "{printed}"
    );
    drop(named);
    let gone = by_name("Two metres");
    assert!(!gone.status.success());
    let said = String::from_utf8_lossy(&gone.stderr).into_owned();
    assert!(
        said.contains("--stream: ") && !said.contains("usage"),
        "{said}"
    );
    std::fs::remove_dir_all(&home).unwrap();
    let bad = digital(&["packet", "--audio", "--baud", "45"]);
    assert!(String::from_utf8_lossy(&bad.stderr).contains("300, 1200"));
    assert!(!digital(&["packet", FIXTURE, "--baud", "300"])
        .status
        .success());
}

/// `--detail` adds a line with the time, the modulation and the octets.
#[test]
fn detail_shows_how_and_when_each_frame_came() {
    let out = digital(&["packet", FIXTURE, "--detail"]);
    assert!(out.status.success());
    let printed = String::from_utf8(out.stdout).unwrap();
    let (detail, plain): (Vec<&str>, Vec<&str>) =
        printed.lines().partition(|line| line.starts_with("    "));
    assert_eq!(plain.join("\n") + "\n", EXPECTED);
    assert_eq!(detail.len(), 9);
    // The destination address comes first, each letter shifted up one bit.
    let start = "    time not known, KISS, 64 bytes: 82 a0 b4 60 60 62";
    assert!(detail[0].starts_with(start), "{}", detail[0]);

    let wav = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fathomdigital-modes/tests/vectors/packet-300.wav"
    );
    let out = digital(&["packet", wav, "--baud", "300", "--detail"]);
    let printed = String::from_utf8(out.stdout).unwrap();
    assert!(
        printed.contains("\n    time not known, 300 baud AFSK, "),
        "{printed}"
    );
}
