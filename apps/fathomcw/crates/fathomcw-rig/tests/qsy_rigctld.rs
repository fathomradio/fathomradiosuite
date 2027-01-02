//! A mock rigctld records the `F` sentence a click-to-tune sends, and the
//! spot frequency is the same RF the command was computed from.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use fathom_core::{round_spot_khz, BandSource, DialChoice, Sideband, Tune};
use fathomcw_rig::{Radio, RadioLink};

#[test]
fn mock_rigctld_qsy_matches_the_spot() {
    // USB, suppressed-carrier dial. Audio 1000 Hz, pitch 600 Hz.
    // RF is dial + audio. The radio is moved so that carrier sits at the pitch.
    let usb = Tune::resolve(600.0, Sideband::Usb, DialChoice::Auto, BandSource::Audio);
    let dial = 14_000_000.0;
    let rf = usb.rf_hz(dial, 1_000.0);
    assert!((rf - 14_001_000.0).abs() < 1e-6, "{rf}");
    assert_eq!(round_spot_khz(rf), 14_001.0);
    let qsy = usb.qsy_hz(rf);
    assert!((qsy - 14_000_400.0).abs() < 1e-6, "{qsy}");
    let heard = qsy_on_mock(&format!("F {qsy:.0}\n"), qsy);
    assert_eq!(heard, format!("F {qsy:.0}\n"));

    // CW, carrier dial. The spot is the dial plus (audio - pitch), and the
    // QSY command is that exact RF.
    let cw = Tune::resolve(600.0, Sideband::Cw, DialChoice::Auto, BandSource::Audio);
    let dial = 7_000_000.0;
    let rf = cw.rf_hz(dial, 1_000.0);
    assert!((rf - 7_000_400.0).abs() < 1e-6, "{rf}");
    assert_eq!(cw.spot_khz(dial, 1_000.0), 7_000.4);
    let qsy = cw.qsy_hz(rf);
    assert!((qsy - rf).abs() < 1e-6);
    let heard = qsy_on_mock(&format!("F {qsy:.0}\n"), qsy);
    assert_eq!(heard, "F 7000400\n");
}

fn qsy_on_mock(expected: &str, hz: f64) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        let mut got = Vec::new();
        let mut buf = [0_u8; 64];
        loop {
            let n = sock.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
            if got.contains(&b'\n') {
                break;
            }
        }
        sock.write_all(b"RPRT 0\n").unwrap();
        String::from_utf8_lossy(&got).into_owned()
    });
    let mut radio = Radio::open(RadioLink::Rigctld {
        host: "127.0.0.1".into(),
        port,
    })
    .unwrap();
    radio.set_frequency_hz(hz).unwrap();
    let got = handle.join().unwrap();
    assert_eq!(got, expected);
    got
}
