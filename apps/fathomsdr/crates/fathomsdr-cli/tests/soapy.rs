//! Receiving through SoapySDR, with a made-up driver that is built here. It
//! needs a C++ compiler as `c++`, which the SoapySDR library needs too.
#![cfg(all(feature = "soapy", unix))]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The folder with the driver.
fn driver() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("fathomsdr-soapy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let flags = Command::new("pkg-config")
            .args(["--cflags", "--libs", "SoapySDR"])
            .output()
            .unwrap();
        let out = Command::new("c++")
            .args(["-std=c++14", "-shared", "-fPIC", "-o"])
            .arg(dir.join("libmadeup.so"))
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/soapy/made_up.cpp"
            ))
            .args(text(&flags.stdout).split_whitespace())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        dir
    })
}

/// Run and also give what the driver wrote down.
fn run(name: &str, args: &[&str]) -> (Output, String) {
    let (mut command, log) = command(name, args);
    let out = command.output().unwrap();
    (out, std::fs::read_to_string(log).unwrap_or_default())
}

/// The program, and where the driver writes.
fn command(name: &str, args: &[&str]) -> (Command, PathBuf) {
    let dir = driver();
    let log = dir.join(format!("{name}.log"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_fathomsdr"));
    command
        .args(args)
        // The drivers of this computer are not looked for.
        .env("SOAPY_SDR_ROOT", dir)
        .env("SOAPY_SDR_PLUGIN_PATH", dir)
        .env("FATHOMSDR_TEST_LOG", &log)
        .env("HOME", dir)
        .env("XDG_DATA_HOME", dir);
    (command, log)
}

#[test]
fn each_kind_of_receiver_is_recorded_at_the_right_frequency() {
    for (kind, how, says, recorded) in [
        // No automatic gain, so what the driver chose.
        (
            "small",
            &["--bias-tee", "on"][..],
            "firmware 2024.02.1 | gain 14.0 dB",
            "ci8 | 1000000",
        ),
        (
            "whole",
            &["--gain", "21", "--ppm", "-3", "--antenna", "B"],
            "gain 22.0 dB",
            "ci16_le | 1000000",
        ),
        ("float", &[], "automatic gain", "cf32_le | 1000000"),
    ] {
        let meta = driver().join(format!("{kind}.sigmf-meta"));
        let meta = meta.to_str().unwrap();
        let from = format!("live:soapy=driver=madeup,serial={kind}");
        let args = ["record", &from, meta, "--center", "7050000"];
        let most = ["--rate-in", "1000000", "--seconds", "1.5"];
        let (out, log) = run(kind, &[&args[..], &most, how].concat());
        let (seen, said) = (text(&out.stdout), text(&out.stderr));
        assert!(out.status.success(), "{said}");
        assert!(said.contains(&format!("Made up {kind} | {says}")), "{said}");
        let losses = usize::from(kind == "whole");
        let told = format!("{losses} gaps | 0 clipped");
        assert!(seen.contains(&told), "{kind}: {seen}{said}");

        assert!(!log.contains("TRANSMIT"), "{log}");
        // On only where asked for, and off before the receiver is closed.
        let supplied = log.contains("bias_tx true\nbias_tx false\n");
        assert_eq!(supplied, kind == "small", "{log}");
        assert_eq!(log.contains("bias"), supplied, "{log}");
        assert!(log.ends_with("closed\n"), "{log}");
        let extra = log.contains("antenna B") && log.contains("CORR -3");
        assert_eq!(extra, kind == "whole", "{log}");

        let (out, _) = run(kind, &["inspect", meta]);
        assert!(text(&out.stdout).contains(recorded));
        let heard = |hz: u32| {
            let (out, _) = run(kind, &["scan", meta, &format!("{hz}:2000:cw")]);
            text(&out.stdout).contains("| open RX")
        };
        assert!(heard(7_110_000), "{kind}");
        assert!(!heard(6_990_000), "{kind}");
    }
}

#[test]
fn a_receiver_that_goes_away_ends_with_the_reason() {
    let from = "live:soapy=driver=madeup,serial=gone";
    let args = ["pipe", from, "7110000:500:cw", "--center", "7050000"];
    let (out, _) = run("gone", &[&args[..], &["--rate-in", "1000000"]].concat());
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("StreamError"));
    assert!(!out.stdout.is_empty());
}

#[test]
fn what_cannot_be_received_is_refused() {
    let one = "driver=madeup,serial=small";
    for (from, center, rate, more, why) in [
        (
            "driver=madeup",
            "7e6",
            "1e6",
            &[][..],
            "choose one of driver=madeup,serial=small driver=",
        ),
        (
            "driver=madeup,serial=other",
            "7e6",
            "1e6",
            &[],
            "finds no such receiver",
        ),
        (one, "7e6", "500000", &[], "250000, 1000000 to 20000000"),
        (one, "5000", "1e6", &[], "cannot tune there"),
        (one, "7e6", "1e6", &["--gain", "50"], "a gain of 0 to 40"),
        (
            one,
            "7e6",
            "1e6",
            &["--ppm", "1"],
            "cannot correct its oscillator",
        ),
        (one, "7e6", "1e6", &["--antenna", "C"], "one of: A, B"),
        (one, "7e6", "1e6", &["--direct", "q"], "is for live:rtl"),
        (
            "driver=madeup,serial=float",
            "7e6",
            "1e6",
            &["--bias-tee", "on"],
            "no switch for a voltage",
        ),
        (
            "driver=madeup,serial=whole",
            "7e6",
            "1e6",
            &["--bias-tee", "on"],
            "no switch for a voltage",
        ),
    ] {
        let from = format!("live:soapy={from}");
        let args = ["pipe", &from, "7e6:500:cw", "--center", center];
        let (out, _) = run("refused", &[&args[..], &["--rate-in", rate], more].concat());
        let said = text(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{why}");
        assert!(said.contains(why), "{why}: {said}");
    }
}

#[test]
fn a_frequency_that_the_driver_does_not_promise_is_tried() {
    let from = "live:soapy=driver=madeup,serial=small";
    let args = ["pipe", from, "6050000000:500:cw", "--center", "6050000000"];
    let how = ["--rate-in", "1000000", "--seconds", "0.2"];
    let (out, _) = run("beyond", &[&args[..], &how].concat());
    let said = text(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("1000000 to 6000000000 Hz"), "{said}");
}

#[test]
fn what_a_receiver_is_can_be_seen_and_changes_nothing() {
    let from = "live:soapy=driver=madeup,serial=small";
    let (out, log) = run("about", &["inputs", from]);
    let seen = text(&out.stdout);
    for line in [
        "Made up small | firmware 2024.02.1\n",
        "tunes 1000000 to 6000000000 Hz",
        "--rate-in 250000, 1000000 to 20000000\n",
        "gain 0 to 40 dB\n",
        "--antenna A, B\n",
        "has --bias-tee\n",
    ] {
        assert!(seen.contains(line), "{line}: {seen}");
    }
    assert_eq!(log, "");
    let (out, _) = run("about", &["inputs", "live:soapy=driver=madeup,serial=gone"]);
    let seen = text(&out.stdout);
    assert!(seen.contains("Made up gone\n"), "{seen}");
    assert!(seen.contains("or automatic\n"), "{seen}");
}

/// The voltage must not stay on when the operator stops the program.
#[test]
fn an_interrupt_takes_the_voltage_off() {
    let from = "live:soapy=driver=madeup,serial=small";
    let args = ["pipe", from, "7110000:500:cw", "--bias-tee", "on"];
    let (mut command, log) = command("stopped", &[&args[..], &["--rate-in", "1000000"]].concat());
    let mut child = command.stdout(std::process::Stdio::null()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let id = child.id().to_string();
    let killed = Command::new("kill").args(["-INT", &id]).status().unwrap();
    assert!(killed.success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    let log = std::fs::read_to_string(log).unwrap();
    assert!(log.ends_with("bias_tx true\nbias_tx false\n"), "{log}");
}
