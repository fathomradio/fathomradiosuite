// SPDX-License-Identifier: GPL-2.0-or-later

//! Suite checks against a fake radio.
//!
//! Each scenario starts `fathom-stationd` in this process over the fake
//! rigctld in [`fathom_rig::rigctld::fake`], drives it the way the apps do
//! through `fathom-client`, and reads back what reached the radio. Nothing
//! here opens a serial port, a sound card or a real rigctld, and nothing
//! keys a real transmitter.
//!
//! The app scenarios in [`apps`] run the FathomLogger, FathomCW,
//! FathomModem and FathomDigital binaries against the same fake when their paths are given.

pub mod apps;
#[cfg(target_os = "linux")]
pub mod portable;
pub mod report;

use std::io::{self, BufRead, BufReader};
use std::net::SocketAddr;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use fathom_client::{Identity, LeasePtt, Session, StationLink, SuiteEvent, SuitePeer};
use fathom_ipc::ReleaseReason;
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, Ptt, RigOptions};
use fathom_stationd::{Config, Running};

pub use report::{Outcome, Report};

/// What a scenario found.
pub type Checked = Result<Vec<String>, String>;

/// A station over `fake`. `armed` allows PTT; otherwise it is passive.
///
/// # Errors
///
/// The station did not start.
pub fn station(fake: &FakeRigctld, armed: bool, max_key: Duration) -> io::Result<Running> {
    station_on(
        fake,
        armed,
        max_key,
        "127.0.0.1:0".parse().expect("address"),
    )
}

/// Same as [`station`], listening on `listen`.
///
/// # Errors
///
/// The station did not start, for example because `listen` is in use.
pub fn station_on(
    fake: &FakeRigctld,
    armed: bool,
    max_key: Duration,
    listen: SocketAddr,
) -> io::Result<Running> {
    fathom_stationd::start(Config {
        listen,
        rig: RigOptions {
            passive_rx: !armed,
            backend: Backend::Rigctld { addr: fake.addr() },
        },
        passive_rx: !armed,
        max_key,
        ..Config::default()
    })
}

/// A bus observer that records every event.
///
/// # Errors
///
/// The station did not answer.
pub fn observer(addr: SocketAddr) -> io::Result<Session> {
    let who = Identity::new(SuitePeer::FathomLogger, "suitecheck-observer", "0");
    match fathom_client::connect(addr, &who)? {
        StationLink::Live(session) => Ok(session),
        StationLink::Standalone { reason } => Err(io::Error::other(reason)),
    }
}

/// Read events from `session` until one matches or `wait` passes.
pub fn wait_event(
    session: &mut Session,
    wait: Duration,
    pred: impl Fn(&SuiteEvent) -> bool,
) -> Option<SuiteEvent> {
    let end = Instant::now() + wait;
    while Instant::now() < end {
        match session.recv_timeout(Duration::from_millis(50)) {
            Ok(Some(event)) if pred(&event) => return Some(event),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

/// Poll `cond` every 10 ms until it holds or `wait` passes. Returns how long it took.
pub fn wait_until(wait: Duration, mut cond: impl FnMut() -> bool) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed() < wait {
        if cond() {
            return Some(start.elapsed());
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

/// Commands the fake has seen that key the radio or ask whether it is keyed.
#[must_use]
pub fn ptt_commands(fake: &FakeRigctld) -> Vec<String> {
    fake.state()
        .commands
        .iter()
        .filter(|line| is_ptt_command(line))
        .cloned()
        .collect()
}

/// `T …`, `\set_ptt …`, `t` and `\get_ptt`.
#[must_use]
pub fn is_ptt_command(line: &str) -> bool {
    let word = line.split_whitespace().next().unwrap_or("");
    matches!(word, "T" | "t" | "\\set_ptt" | "\\get_ptt")
}

/// A one-line count of the commands the fake has seen, such as `f×4 m×4`.
#[must_use]
pub fn trace_summary(fake: &FakeRigctld) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for line in &fake.state().commands {
        let word = line.split_whitespace().next().unwrap_or("").to_string();
        let word = if word == "T" { line.clone() } else { word };
        match counts.iter_mut().find(|(name, _)| *name == word) {
            Some((_, count)) => *count += 1,
            None => counts.push((word, 1)),
        }
    }
    counts
        .iter()
        .map(|(name, count)| format!("`{name}`×{count}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn lease(addr: SocketAddr, client: &str, hold: Duration) -> io::Result<LeasePtt> {
    let who = Identity::new(SuitePeer::FathomModem, client, "0");
    LeasePtt::request(addr, &who, hold)
}

/// A passive station reads the dial and mode, refuses a lease, and sends no
/// PTT command or `t` query.
///
/// # Errors
///
/// What failed.
pub fn passive_station_sends_no_ptt() -> Checked {
    let fake = FakeRigctld::start();
    let running = station(&fake, false, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    let mut watch = observer(running.addr()).map_err(|e| e.to_string())?;
    let denied = match lease(running.addr(), "suitecheck-passive", Duration::from_secs(5)) {
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => true,
        Err(err) => return Err(format!("lease failed oddly: {err}")),
        Ok(_) => false,
    };
    if !denied {
        return Err("a passive station granted a transmit lease".into());
    }
    let polled = wait_until(Duration::from_secs(3), || {
        fake.state().commands.iter().filter(|c| *c == "f").count() >= 3
    });
    if polled.is_none() {
        return Err(format!(
            "the station did not poll the dial: {}",
            trace_summary(&fake)
        ));
    }
    let rig = wait_event(
        &mut watch,
        Duration::from_secs(2),
        |e| matches!(e, SuiteEvent::RigState { snapshot } if snapshot.freq_hz == 14_100_000),
    );
    if rig.is_none() {
        return Err("no rig state with the fake's dial reached the bus".into());
    }
    let ptt = ptt_commands(&fake);
    if !ptt.is_empty() {
        return Err(format!("passive station sent {ptt:?}"));
    }
    Ok(vec![
        "lease refused".into(),
        "rig state 14100000 Hz published".into(),
        format!("trace: {}", trace_summary(&fake)),
        "PTT commands and `t` queries: 0".into(),
    ])
}

/// An armed station keys and unkeys the radio for a lease holder.
///
/// # Errors
///
/// What failed.
pub fn lease_keys_through_cat() -> Checked {
    let fake = FakeRigctld::start();
    let running = station(&fake, true, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    let mut ptt = lease(running.addr(), "suitecheck-key", Duration::from_secs(5))
        .map_err(|e| format!("lease: {e}"))?;
    ptt.set(true).map_err(|e| format!("key: {e}"))?;
    let keyed =
        wait_until(Duration::from_secs(2), || fake.state().ptt).ok_or("the radio was not keyed")?;
    ptt.set(false).map_err(|e| format!("unkey: {e}"))?;
    let unkeyed =
        wait_until(Duration::from_secs(2), || !fake.state().ptt).ok_or("the radio stayed keyed")?;
    drop(ptt);
    let sets: Vec<String> = ptt_commands(&fake)
        .into_iter()
        .filter(|c| c.starts_with('T'))
        .collect();
    if sets.last().map(String::as_str) != Some("T 0") {
        return Err(format!("last PTT command was not T 0: {sets:?}"));
    }
    Ok(vec![
        format!("keyed after {} ms", keyed.as_millis()),
        format!("unkeyed after {} ms", unkeyed.as_millis()),
        format!("PTT commands: {}", sets.join(", ")),
    ])
}

/// The station's watchdog unkeys a lease holder that keeps the key down too long.
///
/// # Errors
///
/// What failed.
pub fn watchdog_unkeys() -> Checked {
    let max_key = Duration::from_millis(600);
    let fake = FakeRigctld::start();
    let running = station(&fake, true, max_key).map_err(|e| e.to_string())?;
    let mut watch = observer(running.addr()).map_err(|e| e.to_string())?;
    let mut ptt = lease(
        running.addr(),
        "suitecheck-watchdog",
        Duration::from_secs(30),
    )
    .map_err(|e| format!("lease: {e}"))?;
    ptt.set(true).map_err(|e| format!("key: {e}"))?;
    wait_until(Duration::from_secs(2), || fake.state().ptt).ok_or("the radio was not keyed")?;
    let start = Instant::now();
    wait_until(Duration::from_secs(5), || !fake.state().ptt)
        .ok_or("the watchdog did not unkey within 5 s")?;
    let after = start.elapsed();
    let released = wait_event(&mut watch, Duration::from_secs(2), |e| {
        matches!(
            e,
            SuiteEvent::PttReleased {
                reason: ReleaseReason::Watchdog,
                ..
            }
        )
    });
    if released.is_none() {
        return Err("no PttReleased with reason watchdog reached the bus".into());
    }
    if running.watchdog_trips() == 0 {
        return Err("the station did not count a watchdog trip".into());
    }
    drop(ptt);
    Ok(vec![
        format!("watchdog limit {} ms", max_key.as_millis()),
        format!("unkeyed {} ms after keying was seen", after.as_millis()),
        format!("watchdog trips: {}", running.watchdog_trips()),
        "PttReleased reason watchdog published".into(),
    ])
}

/// A lease holder that dies while keyed is unkeyed by the station.
///
/// `helper` is this crate's binary; its `hold-key` command leases, keys and
/// waits to be killed.
///
/// # Errors
///
/// What failed.
pub fn owner_crash_unkeys(helper: &Path) -> Checked {
    let fake = FakeRigctld::start();
    let running = station(&fake, true, Duration::from_secs(30)).map_err(|e| e.to_string())?;
    let mut watch = observer(running.addr()).map_err(|e| e.to_string())?;
    let mut child = spawn_holder(helper, running.addr())?;
    let keyed = wait_until(Duration::from_secs(3), || fake.state().ptt);
    if keyed.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        return Err("the helper did not key the radio".into());
    }
    let start = Instant::now();
    child.kill().map_err(|e| format!("kill: {e}"))?;
    let _ = child.wait();
    let unkeyed = wait_until(Duration::from_secs(5), || !fake.state().ptt)
        .ok_or("the radio stayed keyed after the holder was killed")?;
    let released = wait_event(&mut watch, Duration::from_secs(2), |e| {
        matches!(
            e,
            SuiteEvent::PttReleased {
                reason: ReleaseReason::Disconnect,
                ..
            }
        )
    });
    if released.is_none() {
        return Err("no PttReleased with reason disconnect reached the bus".into());
    }
    let _ = start;
    Ok(vec![
        "holder process killed with SIGKILL while keyed".into(),
        format!("unkeyed {} ms later", unkeyed.as_millis()),
        "PttReleased reason disconnect published".into(),
    ])
}

fn spawn_holder(helper: &Path, station: SocketAddr) -> Result<Child, String> {
    let mut child = Command::new(helper)
        .args(["hold-key", "--station", &station.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("start {}: {e}", helper.display()))?;
    let mut line = String::new();
    let read = BufReader::new(child.stdout.take().expect("stdout")).read_line(&mut line);
    if read.is_err() || line.trim() != "keyed" {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("the helper did not report keyed: {line:?}"));
    }
    Ok(child)
}

/// The `hold-key` helper: lease, key, report, and wait to be killed.
///
/// # Errors
///
/// The lease or the key failed.
pub fn hold_key(station: SocketAddr) -> io::Result<()> {
    let mut ptt = lease(station, "suitecheck-holder", Duration::from_secs(60))?;
    ptt.set(true)?;
    println!("keyed");
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

/// While the radio has stopped answering, the station keeps serving its
/// clients, and once the radio answers again the transmitter ends up unkeyed.
///
/// # Errors
///
/// What failed.
pub fn stalled_cat_recovers() -> Checked {
    let fake = FakeRigctld::start();
    let running = station(&fake, true, Duration::from_millis(800)).map_err(|e| e.to_string())?;
    let mut ptt = lease(running.addr(), "suitecheck-stall", Duration::from_secs(30))
        .map_err(|e| format!("lease: {e}"))?;
    ptt.set(true).map_err(|e| format!("key: {e}"))?;
    wait_until(Duration::from_secs(2), || fake.state().ptt).ok_or("the radio was not keyed")?;
    fake.state().stall = true;
    // Wait past the watchdog limit, so the station has sent an unkey the
    // radio does not answer. Does a new client still get a welcome promptly?
    thread::sleep(Duration::from_millis(1200));
    let start = Instant::now();
    let joined = observer(running.addr());
    let welcome = start.elapsed();
    let mut notes = vec![format!(
        "new client during the stall: {} after {} ms",
        if joined.is_ok() {
            "welcomed"
        } else {
            "refused"
        },
        welcome.as_millis()
    )];
    thread::sleep(Duration::from_secs(1));
    fake.state().stall = false;
    let recovered = wait_until(Duration::from_secs(15), || !fake.state().ptt);
    drop(ptt);
    let recovered = recovered.ok_or_else(|| {
        format!(
            "the radio stayed keyed 15 s after it answered again: {}",
            trace_summary(&fake)
        )
    })?;
    notes.push(format!(
        "unkeyed {} ms after the radio answered again",
        recovered.as_millis()
    ));
    if joined.is_err() || welcome > Duration::from_secs(1) {
        return Err(notes.join("; "));
    }
    Ok(notes)
}

/// After rigctld drops every connection, the station reads the dial again.
///
/// # Errors
///
/// What failed.
pub fn cat_reconnects() -> Checked {
    let fake = FakeRigctld::start();
    let running = station(&fake, false, Duration::from_secs(10)).map_err(|e| e.to_string())?;
    wait_until(Duration::from_secs(3), || {
        fake.state().commands.iter().any(|c| c == "f")
    })
    .ok_or("the station did not poll the dial")?;
    fake.disconnect_all();
    let before = fake.state().commands.len();
    let again = wait_until(Duration::from_secs(10), || {
        fake.state().commands[before..].iter().any(|c| c == "f")
    });
    let _ = &running;
    let again = again.ok_or("the station did not read the dial again within 10 s")?;
    Ok(vec![format!(
        "dial read again {} ms after the disconnect",
        again.as_millis()
    )])
}

/// Every scenario that needs nothing but this crate, by name.
#[must_use]
pub fn core_scenarios(helper: &Path) -> Vec<(&'static str, Checked)> {
    vec![
        (
            "passive station sends no PTT",
            passive_station_sends_no_ptt(),
        ),
        (
            "lease keys and unkeys through CAT",
            lease_keys_through_cat(),
        ),
        ("watchdog unkeys a long key", watchdog_unkeys()),
        ("owner crash unkeys", owner_crash_unkeys(helper)),
        ("stalled CAT recovers", stalled_cat_recovers()),
        ("CAT disconnect reconnects", cat_reconnects()),
    ]
}
