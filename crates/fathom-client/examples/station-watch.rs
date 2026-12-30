// SPDX-License-Identifier: GPL-2.0-or-later

//! A read-only station client.
//!
//! Connects to `fathom-stationd`, prints its API version and its report,
//! then prints rig state and CAT health as they change. It never asks for
//! the transmit lease and never tunes.
//!
//! ```text
//! cargo run -p fathom-client --example station-watch -- [--station ADDR] [--seconds N]
//! cargo run -p fathom-client --example station-watch -- --export [--full]
//! ```
//!
//! `--export` prints the report as JSON for a support bundle and exits. It is
//! redacted unless `--full` is given: client ids, audio device names and the
//! radio's address or device path are left out.

use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use fathom_client::{Identity, StationLink, StationReport, SuiteEvent, SuitePeer};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
    };
    let addr: SocketAddr = match value("--station").map(|a| a.parse()) {
        None => fathom_client::default_addr(),
        Some(Ok(addr)) => addr,
        Some(Err(err)) => {
            eprintln!("--station: {err}");
            return ExitCode::from(2);
        }
    };
    let seconds: u64 = value("--seconds")
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    let export = args.iter().any(|a| a == "--export");
    let full = args.iter().any(|a| a == "--full");

    let who = Identity::new(
        SuitePeer::FathomLogger,
        "station-watch",
        env!("CARGO_PKG_VERSION"),
    );
    let mut session = match fathom_client::connect(addr, &who) {
        Ok(StationLink::Live(session)) => session,
        Ok(StationLink::Standalone { reason }) => {
            eprintln!("no station at {addr}: {reason}");
            return ExitCode::FAILURE;
        }
        Err(err) => {
            eprintln!("{addr}: {err}");
            return ExitCode::from(2);
        }
    };
    let report = session.report(Duration::from_secs(2));
    if export {
        return match report {
            Ok(report) => {
                let report = if full { report } else { report.redacted() };
                match serde_json::to_string_pretty(&report) {
                    Ok(json) => {
                        println!("{json}");
                        ExitCode::SUCCESS
                    }
                    Err(err) => {
                        eprintln!("{err}");
                        ExitCode::FAILURE
                    }
                }
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        };
    }
    println!("station API {}", session.peer_api());
    match report {
        Ok(report) => print_report(&report),
        Err(err) => println!("no report: {err}"),
    }
    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end {
        match session.recv_timeout(Duration::from_millis(200)) {
            Ok(Some(SuiteEvent::RigState { snapshot })) => println!(
                "rig: {} Hz {} ({})",
                snapshot.freq_hz, snapshot.mode, snapshot.radio
            ),
            Ok(Some(SuiteEvent::CatHealth { health })) => println!(
                "cat: {} answering={} stale={}",
                health.radio, health.answering, health.stale
            ),
            Ok(Some(SuiteEvent::PttState { client, keyed, .. })) => {
                println!("ptt: {client} keyed={keyed}");
            }
            Ok(Some(SuiteEvent::Fault { text })) => println!("fault: {text}"),
            Ok(_) => {}
            Err(err) => {
                println!("station gone: {err}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

fn print_report(report: &StationReport) {
    println!(
        "fathom-stationd {} up {} s, {}",
        report.version,
        report.uptime_ms / 1000,
        if report.armed {
            "armed"
        } else {
            "passive receive"
        }
    );
    println!(
        "radio: {} ({}), answering={} stale={}",
        report.cat.radio, report.radio_reason, report.cat.answering, report.cat.stale
    );
    println!(
        "dial: {} Hz {} passband {} Hz",
        report.rig.freq_hz, report.rig.mode, report.rig.passband_hz
    );
    match &report.lease {
        Some(lease) => println!(
            "lease {}: {} keyed={}",
            lease.lease, lease.client, lease.keyed
        ),
        None => println!("lease: none"),
    }
    println!(
        "watchdog: {} ms, {} trips",
        report.max_key_ms, report.watchdog_trips
    );
    for client in &report.clients {
        println!(
            "client {}: {} {} (API {})",
            client.client,
            client.peer.as_str(),
            client.version,
            client.api
        );
    }
}
