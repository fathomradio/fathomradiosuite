//! Copying from SoapySDR receivers, with a made-up driver that is built here.
//! It needs a C++ compiler as `c++`, which the SoapySDR library needs too.
#![cfg(all(feature = "soapy", unix))]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Build the driver in a folder of its own.
fn driver(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fathom-soapy-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs", "SoapySDR"])
        .output()
        .unwrap();
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/soapy/made_up.cpp");
    let out = Command::new("c++")
        .args(["-std=c++14", "-O2", "-shared", "-fPIC", "-o"])
        .arg(dir.join("libmadeup.so"))
        .arg(source)
        .args(text(&flags.stdout).split_whitespace())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    dir
}

fn fathom(dir: &PathBuf, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fathom"));
    command
        .args(args)
        // The drivers of this computer are not looked for.
        .env("SOAPY_SDR_ROOT", dir)
        .env("SOAPY_SDR_PLUGIN_PATH", dir)
        .env("FATHOM_TEST_LOG", dir.join("driver.log"))
        .env("HOME", dir)
        .env("XDG_DATA_HOME", dir);
    command
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn two_receivers_are_copied_on_their_own_bands() {
    let dir = driver("copy");
    let port = TcpListener::bind("127.0.0.1:0").unwrap();
    let telnet = port.local_addr().unwrap().to_string();
    drop(port);
    let config = dir.join("empty.toml");
    std::fs::write(&config, "").unwrap();
    let _running = Running(
        fathom(
            &dir,
            &[
                "serve",
                "--config",
                config.to_str().unwrap(),
                "--telnet",
                &telnet,
                "--iq-stream",
                "soapy://driver=madeup,serial=one@7030",
                "--iq-stream",
                "soapy://driver=madeup,serial=two,gain=20,antenna=B@14030/48",
            ],
        )
        .stdout(Stdio::null())
        .spawn()
        .unwrap(),
    );
    let until = Instant::now() + Duration::from_secs(60);
    let mut to = loop {
        match TcpStream::connect(&telnet) {
            Ok(stream) => break stream,
            Err(err) => assert!(Instant::now() < until, "{err}"),
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    to.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    to.write_all(b"N0CALL\r\n").unwrap();
    let mut from = BufReader::new(to);
    let mut seen = String::new();
    let heard = |seen: &str, call: &str, khz: &str| {
        let mut lines = seen.lines();
        lines.any(|line| line.contains("DX de") && line.contains(call) && line.contains(khz))
    };
    while !(heard(&seen, "K1ABC", "7032.0") && heard(&seen, "W1AMXY", "14026.5")) {
        assert!(Instant::now() < until, "{seen}");
        // A line cut by the timeout is continued by the next read.
        let _ = from.read_line(&mut seen);
    }

    let log = std::fs::read_to_string(dir.join("driver.log")).unwrap();
    assert!(!log.contains("TRANSMIT"), "{log}");
    for told in [
        // The lowest rate, and beside the band.
        "one rate 250000",
        "one at 7092500",
        "one automatic",
        "two rate 250000",
        "two at 14092500",
        "two by hand",
        "two gain 20",
        "two antenna B",
    ] {
        assert!(log.lines().any(|line| line == told), "{told}: {log}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn receivers_are_listed_and_what_cannot_be_is_told() {
    let dir = driver("list");
    let out = fathom(&dir, &["receivers"]).output().unwrap();
    assert_eq!(
        text(&out.stdout),
        "soapy://driver=madeup,serial=one | Made up one\n\
         soapy://driver=madeup,serial=two | Made up two\n"
    );
    use fathom_server::iq_stream::{BandSpec, Source};
    use fathom_server::receiver::Receiver;
    // Nothing else in this process has asked for a receiver yet.
    std::env::set_var("SOAPY_SDR_ROOT", &dir);
    std::env::set_var("SOAPY_SDR_PLUGIN_PATH", &dir);
    for (args, why) in [
        (
            "driver=madeup",
            "choose one of driver=madeup,serial=one driver=",
        ),
        ("driver=madeup,serial=other", "no such receiver"),
        ("serial=one,gain=50", "takes a gain of 0 to 40 dB"),
        ("serial=one,ppm=1", "cannot correct its oscillator"),
        ("serial=one,antenna=C", "one of: A, B"),
    ] {
        let spec = BandSpec::parse(&format!("soapy://{args}@7030")).unwrap();
        let Source::Receiver(receiver) = &spec.source else {
            panic!("{args}");
        };
        let err = Receiver::soapy(receiver, spec.slice_khz.unwrap()).err();
        assert!(err.as_ref().is_some_and(|e| e.contains(why)), "{err:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
