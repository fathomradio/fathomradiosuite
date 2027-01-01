// SPDX-License-Identifier: GPL-2.0-or-later

//! `fathom-suitecheck`: run the suite checks against a fake radio and print
//! a Markdown report.
//!
//! ```text
//! fathom-suitecheck [--logger BIN] [--cw BIN] [--modem BIN]
//!                   [--digital BIN] [--note NAME=VALUE]...
//! fathom-suitecheck --portable [--satellite BIN] [--sdr BIN] ...
//! fathom-suitecheck hold-key --station ADDR
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use fathom_suitecheck::{apps, core_scenarios, hold_key, Report};

const HELP: &str = concat!(
    "fathom-suitecheck ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    "\
Tests fathom-stationd and the apps with a simulated radio. No real radio is
used. The tests cover receive only, transmitting, the time limit, a crashed
app, a radio that stops answering and a lost connection.

Usage:
  fathom-suitecheck [OPTIONS]
  fathom-suitecheck hold-key --station ADDR

Options:
  --logger BIN         Also test this fathomlogger program
  --cw BIN             Also test this FathomCW listener (fathom)
  --modem BIN          Also test this fathommodem program
  --digital BIN        Also test this FathomDigital command line program
  --portable           Test that the given apps run without a radio, station or
                       account and contact no other computer. Linux only
  --satellite BIN      The fathomsatellite program, for --portable
  --sdr BIN            The fathomsdr program, for --portable
  --note NAME=VALUE    Add a line to the report header
  -h, --help           Show this help
  -V, --version        Show the version

hold-key is used by the tests: it transmits on the simulated radio, prints
\"keyed\" and waits to be stopped.
"
);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("hold-key") {
        let Some(addr) = value(&args, "--station").and_then(|a| a.parse().ok()) else {
            eprintln!("hold-key needs --station ADDR");
            return ExitCode::from(2);
        };
        return match hold_key(addr) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("hold-key: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("fathom-suitecheck {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let mut left = args.iter();
    while let Some(arg) = left.next() {
        let known = match arg.as_str() {
            "--portable" => true,
            "--logger" | "--cw" | "--modem" | "--digital" | "--satellite" | "--sdr" | "--note" => {
                left.next().is_some()
            }
            _ => {
                eprintln!("fathom-suitecheck: unknown option {arg}. See fathom-suitecheck --help");
                return ExitCode::from(2);
            }
        };
        if !known {
            eprintln!("fathom-suitecheck: {arg} needs a value");
            return ExitCode::from(2);
        }
    }
    let helper = match std::env::current_exe() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("cannot find this program: {err}");
            return ExitCode::FAILURE;
        }
    };
    let mut report = Report::default();
    report
        .context
        .push(("fathom-suitecheck".into(), env!("CARGO_PKG_VERSION").into()));
    report.context.push((
        "platform".into(),
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
    ));
    for note in values(&args, "--note") {
        if let Some((name, value)) = note.split_once('=') {
            report.context.push((name.into(), value.into()));
        }
    }
    let bins = apps::Binaries {
        logger: value(&args, "--logger").map(PathBuf::from),
        cw: value(&args, "--cw").map(PathBuf::from),
        modem: value(&args, "--modem").map(PathBuf::from),
        digital: value(&args, "--digital").map(PathBuf::from),
        satellite: value(&args, "--satellite").map(PathBuf::from),
        sdr: value(&args, "--sdr").map(PathBuf::from),
    };
    if args.iter().any(|a| a == "--portable") {
        #[cfg(target_os = "linux")]
        fathom_suitecheck::portable::run(&bins, &mut report);
        #[cfg(not(target_os = "linux"))]
        report.record("Portable check", Err("it needs Linux".into()));
    } else {
        for (name, result) in core_scenarios(&helper) {
            report.record(name, result);
        }
        apps::run(&bins, &mut report);
    }
    print!("{}", report.markdown());
    if report.failed() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn values(args: &[String], flag: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == flag)
        .map(|w| w[1].clone())
        .collect()
}
