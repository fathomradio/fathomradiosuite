// SPDX-License-Identifier: GPL-2.0-or-later

use super::*;
use crate::IO_TIMEOUT;
use serial2::SerialPort;
use std::io::{Read, Write};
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
        match p.protocol {
            Protocol::Civ { address } => {
                assert!((1..=0xdf).contains(&address), "{}", p.id);
                assert!(!p.second_dial, "{}", p.id);
                assert!(p.max_hz < 10_000_000_000, "{}", p.id);
            }
            Protocol::Text { digits, .. } => {
                // The highest frequency fits even the shorter form.
                let top = 10_u64.pow(digits.unwrap_or(8) as u32);
                assert!(p.max_hz < top, "{}", p.id);
                assert!(p.modes.iter().all(|(_, code)| *code < 36), "{}", p.id);
            }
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
fn ftdx10_shows_how_long_a_frequency_is_before_anything_is_written() {
    run(
        Model::FtDx10,
        &[
            (b"FA;", b"FA007100000;"),
            (b"FA014074000;MD0C;", b""),
            (b"FA;", b"FA014074000;"),
            (b"MD0;", b"MD0C;"),
            (b"FB007030000;FB;", b"FB007030000;"),
            (b"MD0;", b"MD0E;"),
        ],
        |r| {
            assert_eq!(
                r.tune(14_074_000, Some("datau")).unwrap(),
                (14_074_000, "DATAU")
            );
            assert_eq!(r.second_dial(Some(7_030_000)).unwrap(), 7_030_000);
            assert_eq!(r.mode().unwrap(), "PSK");
        },
    );
    // An older radio answers with eight digits and is written to with eight.
    run(
        Model::FtDx3000,
        &[
            (b"FA;", b"FA07100000;"),
            (b"FA14074000;FA;", b"FA14074000;"),
            (b"MD0;", b"MD02;"),
        ],
        |r| {
            assert_eq!(r.frequency_hz().unwrap(), 7_100_000);
            assert_eq!(r.tune(14_074_000, None).unwrap(), (14_074_000, "USB"));
        },
    );
    // No other length is taken, and then nothing is written.
    run(Model::FtDx10, &[(b"FA;", b"FA00014074000;")], |r| {
        assert!(r.tune(14_074_000, Some("USB")).is_err());
    });
}

#[test]
fn kenwood_flagships_use_their_own_mode_commands() {
    run(
        Model::Ts890S,
        &[
            (b"SF000014074000D;FA;", b"FA00014074000;"),
            (b"SF0;", b"SF000014074000D;"),
            (b"FA00007030000;FA;", b"FA00007030000;"),
            (b"SF0;", b"SF0000070300003;"),
            (b"SF0;", b"SF03;"),
        ],
        |r| {
            assert_eq!(
                r.tune(14_074_000, Some("DATAU")).unwrap(),
                (14_074_000, "DATAU")
            );
            assert_eq!(r.tune(7_030_000, None).unwrap(), (7_030_000, "CW"));
            assert!(r.mode().is_err());
        },
    );
    // Its codes go on past F.
    run(
        Model::Ts990S,
        &[
            (b"FA00014074000;OM0H;FA;", b"FA00014074000;"),
            (b"OM0;", b"OM0H;"),
        ],
        |r| {
            assert_eq!(
                r.tune(14_074_000, Some("DATA2U")).unwrap(),
                (14_074_000, "DATA2U")
            );
        },
    );
}

#[test]
fn icoms_answer_from_their_own_address() {
    run(
        Model::Ic9700,
        &[
            (
                b"\xfe\xfe\xa2\xe0\x05\x00\x00\x20\x96\x12\xfd",
                b"\xfe\xfe\xe0\xa2\xfb\xfd",
            ),
            (b"\xfe\xfe\xa2\xe0\x06\x17\xfd", b"\xfe\xfe\xe0\xa2\xfb\xfd"),
            (
                b"\xfe\xfe\xa2\xe0\x03\xfd",
                b"\xfe\xfe\xe0\xa2\x03\x00\x00\x20\x96\x12\xfd",
            ),
            (
                b"\xfe\xfe\xa2\xe0\x04\xfd",
                b"\xfe\xfe\xe0\xa2\x04\x17\x01\xfd",
            ),
        ],
        |r| {
            assert_eq!(
                r.tune(1_296_200_000, Some("DV")).unwrap(),
                (1_296_200_000, "DV")
            );
            // The receiver levels were only read up for the IC-7300.
            assert!(r.signal_strength().is_err());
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
    // Any CI-V radio can be at another address. A text radio has none.
    opts.civ_address = Some(0x42);
    opts.model = Model::Ic7610;
    assert!(opts.validate().is_ok());
    opts.model = Model::FtDx10;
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

#[test]
fn the_scope_comes_between_other_replies_and_is_left_as_it_was() {
    // 14.000 to 14.350 MHz in one frame of its own, out of range.
    const STOPPED: &[u8] = b"\xfe\xfe\xe0\x94\x27\x00\x00\x01\x01\x01\x00\x00\x00\x14\x00\x00\x00\x35\x14\x00\x01\xfd\xfe\xfe\xe0\x94\xfb\xfd";
    const DIAL: &[u8] = b"\xfe\xfe\xe0\x94\x27\x00\x00\x01\x01\x01\x00\x00\x00\x14\x00\x00\x00\x35\x14\x00\x01\xfd\xfe\xfe\xe0\x94\x03\x00\x40\x07\x14\x00\xfd";
    const OK: &[u8] = b"\xfe\xfe\xe0\x94\xfb\xfd";
    run(
        Model::Ic7300,
        &[
            (
                b"\xfe\xfe\x94\xe0\x27\x10\xfd",
                b"\xfe\xfe\xe0\x94\x27\x10\x00\xfd",
            ),
            (b"\xfe\xfe\x94\xe0\x27\x10\x01\xfd", OK),
            (b"\xfe\xfe\x94\xe0\x27\x11\x01\xfd", OK),
            (b"\xfe\xfe\x94\xe0\x03\xfd", DIAL),
            (
                b"\xfe\xfe\x94\xe0\x04\xfd",
                b"\xfe\xfe\xe0\x94\x04\x01\x01\xfd",
            ),
            (b"\xfe\xfe\x94\xe0\x27\x14\x00\x00\xfd", OK),
            // 50 kHz to each side.
            (b"\xfe\xfe\x94\xe0\x27\x15\x00\x00\x00\x05\x00\x00\xfd", OK),
            (b"\xfe\xfe\x94\xe0\x27\x11\x00\xfd", STOPPED),
            (b"\xfe\xfe\x94\xe0\x27\x10\x00\xfd", OK),
        ],
        |r| {
            r.start_scope().unwrap();
            assert_eq!(r.frequency_hz().unwrap(), 14_074_000);
            assert_eq!(r.mode().unwrap(), "USB");
            let sweep = r.read_scope(Instant::now()).unwrap().unwrap();
            assert_eq!((sweep.low_hz, sweep.high_hz), (14_000_000, 14_350_000));
            r.set_scope_width(100_000).unwrap();
            assert!(r.set_scope_width(99_999).is_err());
            r.stop_scope().unwrap();
            r.stop_scope().unwrap();
            assert!(r.set_scope_width(100_000).is_err());
        },
    );
}

#[test]
fn other_makers_keep_their_own_addresses_and_modes() {
    run(
        Model::G90,
        &[
            (
                b"\xfe\xfe\x88\xe0\x03\xfd",
                b"\xfe\xfe\xe0\x88\x03\x00\x40\x07\x14\x00\xfd",
            ),
            (
                b"\xfe\xfe\x88\xe0\x04\xfd",
                b"\xfe\xfe\xe0\x88\x04\x01\x02\xfd",
            ),
        ],
        |r| {
            assert_eq!(r.frequency_hz().unwrap(), 14_074_000);
            assert_eq!(r.mode().unwrap(), "USB");
        },
    );
    for model in [Model::Qmx, Model::Flex6000] {
        let script: &[Exchange] = if model == Model::Qmx {
            &[
                (b"FA00014074000;MD6;FA;", b"FA00014074000;"),
                (b"MD;", b"MD6;"),
                (b"MD;", b"MD8;"),
            ]
        } else {
            &[
                (b"FA00014074000;MD9;FA;", b"FA00014074000;"),
                (b"MD;", b"MD9;"),
                (b"MD;", b"MD8;"),
            ]
        };
        run(model, script, |r| {
            let tuned = r.tune(14_074_000, Some("DATAU")).unwrap();
            assert_eq!(tuned, (14_074_000, "DATAU"));
            // Tuning the antenna is no mode, and cannot be asked for.
            assert!(r.mode().is_err());
            assert!(r.tune(14_074_000, Some("TUNE")).is_err());
        });
    }
}
