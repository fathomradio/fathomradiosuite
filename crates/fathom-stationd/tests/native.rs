// SPDX-License-Identifier: GPL-2.0-or-later

//! Exercise the same one-shot diagnostic an operator runs before starting the station.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

#[test]
fn one_shot_reports_only_a_confirmed_dial() {
    for valid in [true, false] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let fake = std::thread::spawn(move || {
            let (mut port, _) = listener.accept().unwrap();
            port.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut request = [0; 3];
            port.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"FA;");
            if valid {
                port.write_all(b"FA00014074000;").unwrap();
                port.read_exact(&mut request).unwrap();
                assert_eq!(&request, b"MD;");
                port.write_all(b"MD2;").unwrap();
            } else {
                port.write_all(b"?;").unwrap();
            }
            assert_eq!(port.read(&mut request).unwrap(), 0);
        });
        let out = Command::new(env!("CARGO_BIN_EXE_fathom-stationd"))
            .args([
                "check-native",
                "--native",
                "ts-590sg",
                "--cat-bridge",
                &addr.to_string(),
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.success(), valid);
        if valid {
            assert!(String::from_utf8_lossy(&out.stdout).contains("14074000 Hz  USB  passive"));
        } else {
            assert!(out.stdout.is_empty());
            assert!(String::from_utf8_lossy(&out.stderr).contains("reading frequency"));
        }
        fake.join().unwrap();
    }
}
