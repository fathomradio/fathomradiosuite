// SPDX-License-Identifier: GPL-2.0-or-later

//! The program itself, without a station or a sound card.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn it_ends_with_the_app_that_started_it() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fathom-voice"))
        .args(["--messages", ".", "--output", "none", "--send"])
        .args(["--station", "127.0.0.1:9", "--until-stdin-ends"])
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none(), "it runs until then");
    drop(child.stdin.take());
    let began = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        if began.elapsed() > Duration::from_secs(5) {
            child.kill().unwrap();
            panic!("it went on without its app");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
