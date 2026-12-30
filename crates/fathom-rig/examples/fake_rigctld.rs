// SPDX-License-Identifier: GPL-2.0-or-later

//! A stand-in for rigctld, for the manager tests. It controls no radio.
//!
//! It takes the arguments the manager passes and serves the fake NET rigctl
//! protocol on `127.0.0.1` and the `-t` port until it is killed. Its
//! `--version` line is not Hamlib's, so it is only started through a test
//! wrapper named `rigctld`.

use std::time::Duration;

use fathom_rig::rigctld::fake::FakeRigctld;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port = args
        .iter()
        .position(|arg| arg == "-t")
        .and_then(|at| args.get(at + 1))
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or_else(|| {
            eprintln!("usage: fake_rigctld -t PORT");
            std::process::exit(2);
        });
    let fake = match FakeRigctld::start_on(port) {
        Ok(fake) => fake,
        Err(err) => {
            eprintln!("bind: {err}");
            std::process::exit(1);
        }
    };
    eprintln!("fake rigctld on {}", fake.addr());
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}
