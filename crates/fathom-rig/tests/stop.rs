// SPDX-License-Identifier: GPL-2.0-or-later

//! What a process that keys does when it is told to end.
#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use fathom_rig::ptt::{Ptt, PttSwitch};

struct Printed;

impl Ptt for Printed {
    fn set(&mut self, on: bool) -> std::io::Result<()> {
        use std::io::Write;
        writeln!(std::io::stderr(), "ptt {on}")
    }
    fn describe(&self) -> String {
        "printed".into()
    }
}

/// Not a check: the process that the tests below end.
#[test]
#[ignore = "run by the other tests"]
fn child() {
    fathom_rig::install_tx_release();
    let switch = PttSwitch::new(Box::new(Printed), Duration::from_secs(60)).unwrap();
    if std::env::var_os("FATHOM_TEST_KEYS").is_some() {
        std::mem::forget(switch.key().unwrap());
    }
    eprintln!("ready");
    std::thread::sleep(Duration::from_secs(30));
}

fn end_with(signal: i32, keys: bool) {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["child", "--exact", "--ignored", "--nocapture"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if keys {
        command.env("FATHOM_TEST_KEYS", "1");
    }
    let mut child = command.spawn().unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .filter(|line| line.starts_with("ptt") || line == "ready");
    while lines.next().unwrap() != "ready" {}
    let since = Instant::now();
    let pid = child.id().to_string();
    let sent = Command::new("kill")
        .args([format!("-{signal}"), pid])
        .status()
        .unwrap();
    assert!(sent.success());
    assert_eq!(lines.next().as_deref(), Some("ptt false"));
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(signal));
    assert!(since.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_closed_terminal_unkeys_and_ends_the_process() {
    end_with(1, true);
}

#[test]
fn a_process_that_is_not_keyed_ends_at_once_when_it_is_told() {
    end_with(15, false);
}
