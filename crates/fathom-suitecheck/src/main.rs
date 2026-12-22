// SPDX-License-Identifier: MIT

//! `fathom-suitecheck`: run the suite checks against a fake radio and print
//! a Markdown report.
//!
//! ```text
//! fathom-suitecheck [--logger BIN] [--cw BIN] [--modem BIN]
//!                   [--digital BIN] [--note NAME=VALUE]...
//! fathom-suitecheck hold-key --station ADDR
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use fathom_suitecheck::{apps, core_scenarios, hold_key, Report};

const HELP: &str = "\
fathom-suitecheck runs fathom-stationd over a fake rigctld and checks
passive receive, keying, the watchdog, an owner crash, a stalled radio and
a CAT disconnect. Nothing touches a real radio.

  --logger BIN         Also run the fathomlogger binary
  --cw BIN             Also run the FathomCW listener (fathom)
  --modem BIN          Also run the fathommodem binary
  --digital BIN        Also run the FathomDigital command line
  --note NAME=VALUE    Add a line to the report header (revisions, OS)
  --help

  hold-key --station ADDR   Helper: lease, key, print keyed, wait to be killed
";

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
    for (name, result) in core_scenarios(&helper) {
        report.record(name, result);
    }
    let bins = apps::Binaries {
        logger: value(&args, "--logger").map(PathBuf::from),
        cw: value(&args, "--cw").map(PathBuf::from),
        modem: value(&args, "--modem").map(PathBuf::from),
        digital: value(&args, "--digital").map(PathBuf::from),
    };
    apps::run(&bins, &mut report);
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
