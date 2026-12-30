// SPDX-License-Identifier: GPL-2.0-or-later

use super::*;
use std::{net::TcpListener, thread};

type Exchange = (&'static [u8], &'static [u8]);
fn replay(stream: &mut (impl Read + Write), script: &[Exchange]) {
    for (expected, reply) in script {
        let mut got = vec![0; expected.len()];
        stream.read_exact(&mut got).unwrap();
        assert_eq!(&got, expected);
        for chunk in reply.chunks(3) {
            stream.write_all(chunk).unwrap();
        }
    }
}

fn run(model: Model, script: &'static [Exchange], check: impl FnOnce(&mut Session)) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let options = Options {
        model,
        port: Port::Bridge(listener.local_addr().unwrap()),
        civ_address: None,
    };
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
        replay(&mut stream, script);
        let mut extra = [0];
        assert_eq!(stream.read(&mut extra).unwrap(), 0, "unexpected command");
    });
    let mut radio = options.connect().unwrap();
    check(&mut radio);
    drop(radio);
    handle.join().unwrap();
}

#[test]
fn profiles_round_trip_and_modes_are_unambiguous() {
    for p in PROFILES {
        assert_eq!(p.id.parse::<Model>().unwrap(), p.model);
        for (i, (name, code)) in p.modes.iter().enumerate() {
            assert!(p.modes[..i].iter().all(|(n, c)| n != name && c != code));
        }
    }
    assert!("unknown".parse::<Model>().is_err());
}

#[test]
fn kenwood_unsolicited_reports_and_verified_writes() {
    run(
        Model::Ts590Sg,
        &[
            (b"FA;", b"IF123;FA00014074000;"),
            (b"MD;", b"MD2;"),
            (b"FA00007030000;MD3;FA;", b"FA00007030000;"),
            (b"MD;", b"MD3;"),
            (b"FB00014074000;FB;", b"FB00014074000;"),
        ],
        |r| {
            assert_eq!(r.frequency_hz().unwrap(), 14_074_000);
            assert_eq!(r.mode().unwrap(), "USB");
            assert_eq!(r.tune(7_030_000, Some("cw")).unwrap(), (7_030_000, "CW"));
            assert_eq!(r.second_dial(Some(14_074_000)).unwrap(), 14_074_000);
        },
    );
}

#[test]
fn yaesu_uses_nine_digits_and_hex_mode() {
    run(
        Model::Ft991A,
        &[
            (b"FA014074000;MD0C;FA;", b"FA014074000;"),
            (b"MD0;", b"MD0C;"),
        ],
        |r| {
            assert_eq!(
                r.tune(14_074_000, Some("DATAU")).unwrap(),
                (14_074_000, "DATAU")
            );
        },
    );
}

#[test]
fn elecraft_data_and_mismatched_frequency() {
    run(
        Model::K3,
        &[
            (b"MD;", b"MD6;"),
            (b"FA00007030000;FA;", b"FA00007031000;"),
            (b"MD;", b"MD3;"),
        ],
        |r| {
            assert_eq!(r.mode().unwrap(), "DATA");
            assert!(r.tune(7_030_000, None).is_err());
        },
    );
}

#[test]
fn civ_ignores_echo_and_other_controllers_and_checks_ack() {
    run(Model::Ic7300,&[
        (b"\xfe\xfe\x94\xe0\x05\x00\x40\x07\x14\x00\xfd",b"\xfe\xfe\xe0\x94\xfb\xfd"),
        (b"\xfe\xfe\x94\xe0\x06\x01\xfd",b"\xfe\xfe\xe0\x94\xfb\xfd"),
        (b"\xfe\xfe\x94\xe0\x03\xfd",b"\xfe\xfe\x94\xe0\x03\xfd\xfe\xfe\xe0\x98\x03\x00\xfd\xfe\xfe\xe0\x94\x03\x00\x40\x07\x14\x00\xfd"),
        (b"\xfe\xfe\x94\xe0\x04\xfd",b"\xfe\xfe\xe0\x94\x04\x01\x02\xfd")
    ],|r|assert_eq!(r.tune(14_074_000,Some("USB")).unwrap(),(14_074_000,"USB")));
}

#[test]
fn civ_refusals_and_bad_bcd_do_not_publish_a_dial() {
    run(
        Model::Ic7300,
        &[
            (
                b"\xfe\xfe\x94\xe0\x03\xfd",
                b"\xfe\xfe\xe0\x94\x03\x0a\x40\x07\x14\x00\xfd",
            ),
            (
                b"\xfe\xfe\x94\xe0\x05\x00\x40\x07\x14\x00\xfd",
                b"\xfe\xfe\xe0\x94\xfa\xfd",
            ),
        ],
        |r| {
            assert!(r.frequency_hz().is_err());
            assert!(r.tune(14_074_000, Some("CW")).is_err());
        },
    );
}

#[test]
fn invalid_requests_write_nothing() {
    run(Model::Ic7300, &[], |r| {
        assert!(r.tune(0, None).is_err());
        assert!(r.tune(u64::MAX, None).is_err());
        assert!(r.tune(7_000_000, Some("USB;TX")).is_err());
        assert!(r.second_dial(Some(7_000_000)).is_err());
    });
}

#[test]
fn text_errors_are_not_dial_data() {
    run(
        Model::Ts590Sg,
        &[
            (b"FA;", b"FA0001X074000;"),
            (b"FA;", b"FA123;"),
            (b"MD;", b"?;"),
            (b"MD;", b"MDZ;"),
        ],
        |r| {
            assert!(r.frequency_hz().is_err());
            assert!(r.frequency_hz().is_err());
            assert!(r.mode().is_err());
            assert!(r.mode().is_err());
        },
    );
}

#[test]
fn remote_bridge_and_reserved_address_are_rejected_before_connect() {
    let mut opts = Options {
        model: Model::Ic7300,
        port: Port::Bridge("192.0.2.1:9876".parse().unwrap()),
        civ_address: None,
    };
    assert!(opts.validate().is_err());
    opts.port = Port::Bridge("127.0.0.1:1234".parse().unwrap());
    opts.civ_address = Some(0xe0);
    assert!(opts.validate().is_err());
}

#[cfg(unix)]
#[test]
fn serial_pair_exercises_binary_io() {
    let (device, mut peer) = SerialPort::pair().unwrap();
    let handle = thread::spawn(move || {
        peer.set_read_timeout(IO_TIMEOUT).unwrap();
        replay(
            &mut peer,
            &[(
                b"\xfe\xfe\x90\xe0\x04\xfd",
                b"\xfe\xfe\xe0\x90\x04\x03\x01\xfd",
            )],
        );
        peer
    });
    let options = Options {
        model: Model::Ic7300,
        port: Port::Serial {
            path: "pair".into(),
            baud: 19_200,
        },
        civ_address: Some(0x90),
    };
    let mut session = Session::over(options, Wire::Serial(device));
    assert_eq!(session.mode().unwrap(), "CW");
    handle.join().unwrap();
}

#[test]
fn a_lost_port_opens_again_and_nothing_is_sent_twice() {
    let bridge = TcpListener::bind("127.0.0.1:0").unwrap();
    let options = Options {
        model: Model::Ts590Sg,
        port: Port::Bridge(bridge.local_addr().unwrap()),
        civ_address: None,
    };
    let mut session = options.connect().unwrap();
    let (first, _) = bridge.accept().unwrap();
    drop(first);
    assert!(session.tune(14_074_000, Some("USB")).is_err());
    // Closed until it is asked to look, and not at once either.
    let gone = session.frequency_hz().unwrap_err();
    assert_eq!(gone.kind(), io::ErrorKind::NotConnected);
    assert!(session.reconnect().is_err());
    session.reopen_at = Instant::now();
    session.reconnect().unwrap();
    let (mut second, _) = bridge.accept().unwrap();
    let radio = thread::spawn(move || {
        second.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
        // The dial is read. The lost change is not made after all.
        replay(&mut second, &[(b"FA;", b"FA00007100000;")]);
        second
    });
    assert_eq!(session.frequency_hz().unwrap(), 7_100_000);
    // Silence is not a lost port.
    let quiet = radio.join().unwrap();
    assert!(session.frequency_hz().is_err());
    assert!(session.wire.is_some());
    drop(quiet);
}

#[test]
fn receiver_controls_match_the_subcommand_and_read_back_actual_values() {
    run(
        Model::Ic7300,
        &[
            (
                b"\xfe\xfe\x94\xe0\x15\x02\xfd",
                b"\xfe\xfe\xe0\x94\x15\x11\x00\x02\xfd\xfe\xfe\xe0\x94\x15\x02\x01\x23\xfd",
            ),
            (
                b"\xfe\xfe\x94\xe0\x14\x02\x02\x55\xfd",
                b"\xfe\xfe\xe0\x94\xfb\xfd",
            ),
            (
                b"\xfe\xfe\x94\xe0\x14\x02\xfd",
                b"\xfe\xfe\xe0\x94\x14\x02\x02\x54\xfd",
            ),
            (
                b"\xfe\xfe\x94\xe0\x16\x22\x01\xfd",
                b"\xfe\xfe\xe0\x94\xfb\xfd",
            ),
            (
                b"\xfe\xfe\x94\xe0\x16\x22\xfd",
                b"\xfe\xfe\xe0\x94\x16\x22\x01\xfd",
            ),
            (
                b"\xfe\xfe\x94\xe0\x15\x02\xfd",
                b"\xfe\xfe\xe0\x94\x15\x02\x02\x56\xfd",
            ),
        ],
        |r| {
            assert_eq!(r.signal_strength().unwrap(), 123);
            assert_eq!(r.level(Level::RfGain, Some(255)).unwrap(), 254);
            assert!(r
                .receiver_switch(ReceiverSwitch::NoiseBlanker, Some(true))
                .unwrap());
            assert!(r.signal_strength().is_err());
        },
    );
    run(Model::K3, &[], |r| {
        assert!(r.level(Level::Squelch, Some(200)).is_err());
        assert!(r
            .receiver_switch(ReceiverSwitch::NoiseReduction, None)
            .is_err());
    });
}
