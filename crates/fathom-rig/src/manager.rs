// SPDX-License-Identifier: GPL-2.0-or-later

//! A supervised `rigctld` for apps that let the operator start one.
//!
//! [`RigctldManager`] is opt-in, like [`crate::Backend::ManagedRigctld`]:
//! nothing starts until [`RigctldManager::start`] is called. The daemon
//! listens on `127.0.0.1` only. When a NET rigctl server already answers on
//! the port it is used as it is and never stopped. A port held by something
//! else is refused.
//!
//! A rigctld this manager started is restarted when it exits, after 1, 2,
//! 4 ... up to 30 seconds; a run that stayed up for a minute resets the
//! delay. A setup error that a restart cannot fix (an unknown model, a port
//! that is in use, no permission for the serial device) stops the retries.
//! [`crate::shutdown`] stops it and its supervisor does not restart it.
//!
//! Nothing here sends PTT or the rigctl `t` command. The only command sent
//! is `f`, to see whether the radio answers.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::rigctld::{
    command, find_rigctld, kill, register, rigctld_version, stop_epoch, unregister, ChildSlot,
    RigctldConfig,
};
use crate::{require_loopback, CONNECT_TIMEOUT};

/// Lines of rigctld's stderr kept for the operator.
const LOG_LINES: usize = 20;

/// What is on a NET rigctl address right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// Nothing is listening.
    Free,
    /// A NET rigctl server answered a frequency query.
    Rigctld,
    /// Something accepted the connection but did not answer like rigctld.
    Other,
}

/// Connect to `addr` and ask for the frequency.
///
/// # Errors
///
/// `addr` is not loopback. Nothing is contacted.
pub fn probe(addr: SocketAddr) -> std::io::Result<Probe> {
    require_loopback(addr)?;
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) else {
        return Ok(Probe::Free);
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(b"f\n").is_err() {
        return Ok(Probe::Other);
    }
    Ok(match read_line(&mut stream) {
        Some(line) if line.starts_with("RPRT") || line.parse::<f64>().is_ok() => Probe::Rigctld,
        _ => Probe::Other,
    })
}

/// Ask the rigctld at `addr` for the dial, in hertz.
///
/// # Errors
///
/// `addr` is not loopback, nothing answers, or the radio behind it does not.
/// The message is rigctld's own reply when it sent one.
pub fn ask_radio(addr: SocketAddr) -> Result<u64, String> {
    require_loopback(addr).map_err(|err| err.to_string())?;
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
        .map_err(|err| format!("connect {addr}: {err}"))?;
    // A radio behind rigctld can take Hamlib's own retries to answer.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(6)));
    stream.write_all(b"f\n").map_err(|err| err.to_string())?;
    let line = read_line(&mut stream).ok_or("no answer")?;
    match line.parse::<f64>() {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Ok(hz) if hz.is_finite() && hz >= 1.0 => Ok(hz.round() as u64),
        _ => Err(line),
    }
}

fn read_line(stream: &mut impl Read) -> Option<String> {
    let mut got = Vec::new();
    let mut byte = [0_u8; 1];
    while got.len() < 256 {
        match stream.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break,
            Ok(1) => got.push(byte[0]),
            _ if got.is_empty() => return None,
            _ => break,
        }
    }
    Some(String::from_utf8_lossy(&got).trim().to_string())
}

/// `phrase` in `text` as whole words: "io error" is not found in "radio
/// error", nor "error 2" in "error 22".
fn has_phrase(text: &str, phrase: &str) -> bool {
    let is_word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
    text.match_indices(phrase).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + phrase.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

fn has_any(text: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| has_phrase(text, phrase))
}

/// Why rigctld failed, in words for the operator, from what it wrote to
/// stderr. `None` when the log does not say.
#[must_use]
pub fn explain_failure(log: &[String], device: &str) -> Option<String> {
    let text = log.join("\n").to_ascii_lowercase();
    let device = match device.trim() {
        "" => "the radio's port",
        device => device,
    };
    if is_unknown_model(&text) {
        return Some("This Hamlib has no such radio model. Pick the radio from the list.".into());
    }
    if has_any(
        &text,
        &[
            "address already in use",
            "only one usage of each socket address",
        ],
    ) {
        return Some(
            "rigctld's port is already in use by another program. Pick another port, or close the program using it."
                .into(),
        );
    }
    if has_any(
        &text,
        &[
            "device or resource busy",
            "resource busy",
            "access is denied",
        ],
    ) {
        return Some(format!(
            "{device} is busy or in use by another program. Close the other program, or share the radio through one rigctld."
        ));
    }
    if has_phrase(&text, "permission denied") {
        return Some(format!(
            "No permission to open {device}. On Linux, add your user to the dialout (or uucp) group and log in again."
        ));
    }
    if has_any(&text, &["unable to open", "serial_open"])
        && has_any(&text, &["no such file", "cannot find"])
    {
        return Some(format!(
            "{device} was not found. Check the cable and pick the port again."
        ));
    }
    if has_any(
        &text,
        &[
            "communication timed out",
            "timed out",
            "protocol error",
            "rig_open: error",
            "io error",
        ],
    ) {
        return Some(format!(
            "The radio is not responding on {device}. Check that it is on, the model, the baud rate and, on Icom, the CI-V address."
        ));
    }
    None
}

fn is_unknown_model(text: &str) -> bool {
    has_any(text, &["unknown rig num", "unknown rig model"])
        || (has_phrase(text, "rig_init") && has_phrase(text, "unknown"))
}

/// Errors a restart will not fix. Retrying would only hold the port or the
/// device for nothing.
fn is_setup_error(log: &[String]) -> bool {
    let text = log.join("\n").to_ascii_lowercase();
    is_unknown_model(&text)
        || has_any(
            &text,
            &[
                "address already in use",
                "only one usage of each socket address",
                "permission denied",
                "access is denied",
                "no such file",
                "cannot find",
                "invalid option",
                "unrecognized option",
                "usage",
            ],
        )
}

/// What a managed rigctld is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ManagerState {
    /// Not started, or stopped.
    #[default]
    Off,
    /// Started; the first attempt has not finished.
    Starting,
    /// This manager's rigctld answers on its port.
    Running,
    /// Another NET rigctl server already answers on the port and is used
    /// as it is. It is never stopped by this manager.
    External,
    /// This manager's rigctld exited and is waiting to start again.
    Restarting,
    /// It will not start with these settings. `error` says why.
    Failed,
}

impl ManagerState {
    /// The state as one lowercase word.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::External => "external",
            Self::Restarting => "restarting",
            Self::Failed => "failed",
        }
    }
}

/// What the operator sees about a managed rigctld.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RigctldStatus {
    /// What it is doing.
    pub state: ManagerState,
    /// True when this manager started it and will stop it.
    pub ours: bool,
    /// Where it answers. Always loopback.
    pub addr: Option<SocketAddr>,
    /// The program started.
    pub program: Option<String>,
    /// Its `--version` line.
    pub version: Option<String>,
    /// Its process id while it runs.
    pub pid: Option<u32>,
    /// Restarts since [`RigctldManager::start`].
    pub restarts: u32,
    /// Why it or its radio is not working. Safe to show the operator.
    pub error: Option<String>,
    /// The last lines it wrote to stderr.
    pub log: Vec<String>,
    /// The radio answered through it at the last check.
    pub radio_ok: bool,
}

/// How a supervisor waits between restarts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestartPolicy {
    /// First wait after an exit. One second by default.
    pub first: Duration,
    /// Longest wait. Thirty seconds by default.
    pub max: Duration,
    /// A run that stayed up this long resets the wait. One minute by default.
    pub healthy: Duration,
    /// How long rigctld may take to open its port before the log is read
    /// for a reason to show. Four seconds by default.
    pub explain_after: Duration,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            first: Duration::from_secs(1),
            max: Duration::from_secs(30),
            healthy: Duration::from_secs(60),
            explain_after: Duration::from_secs(4),
        }
    }
}

impl RestartPolicy {
    fn delay(self, restarts: u32) -> Duration {
        self.first
            .saturating_mul(2_u32.saturating_pow(restarts.min(16)))
            .min(self.max.max(self.first))
    }
}

#[derive(Default)]
struct Inner {
    generation: u64,
    settled: bool,
    status: RigctldStatus,
    log: VecDeque<String>,
    child: Option<ChildSlot>,
}

#[derive(Default)]
struct Shared {
    inner: Mutex<Inner>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn current(&self, generation: u64) -> bool {
        self.lock().generation == generation
    }

    /// Change the status of `generation`, if it is still current.
    fn update(&self, generation: u64, settle: bool, change: impl FnOnce(&mut RigctldStatus)) {
        {
            let mut inner = self.lock();
            if inner.generation != generation {
                return;
            }
            change(&mut inner.status);
            if settle {
                inner.settled = true;
            }
        }
        self.changed.notify_all();
    }

    fn fail(&self, generation: u64, error: String) {
        self.update(generation, true, |status| {
            status.state = ManagerState::Failed;
            status.error = Some(error);
            status.pid = None;
            status.radio_ok = false;
        });
    }

    fn push_log(&self, generation: u64, line: String) {
        let mut inner = self.lock();
        if inner.generation != generation {
            return;
        }
        if inner.log.len() == LOG_LINES {
            inner.log.pop_front();
        }
        inner.log.push_back(line);
    }

    fn log(&self) -> Vec<String> {
        self.lock().log.iter().cloned().collect()
    }

    fn stop(&self) {
        let child = {
            let mut inner = self.lock();
            inner.generation += 1;
            inner.settled = true;
            inner.status = RigctldStatus::default();
            inner.log.clear();
            inner.child.take()
        };
        self.changed.notify_all();
        if let Some(child) = child {
            unregister(&child);
        }
    }
}

struct Handle {
    shared: Arc<Shared>,
    policy: RestartPolicy,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

/// Starts, watches and stops one rigctld. Clones share it; it is stopped
/// when the last clone is dropped.
#[derive(Clone)]
pub struct RigctldManager {
    handle: Arc<Handle>,
}

impl Default for RigctldManager {
    fn default() -> Self {
        Self::new()
    }
}

impl RigctldManager {
    /// A manager with nothing started.
    #[must_use]
    pub fn new() -> Self {
        Self::with_policy(RestartPolicy::default())
    }

    /// [`Self::new`] with other restart times.
    #[must_use]
    pub fn with_policy(policy: RestartPolicy) -> Self {
        Self {
            handle: Arc::new(Handle {
                shared: Arc::default(),
                policy,
            }),
        }
    }

    /// The current status. Never contacts rigctld.
    #[must_use]
    pub fn status(&self) -> RigctldStatus {
        let inner = self.handle.shared.lock();
        let mut status = inner.status.clone();
        status.log = inner.log.iter().cloned().collect();
        status
    }

    /// Start with `config`, replacing what ran before, and wait up to `wait`
    /// for the first attempt to finish.
    pub fn start(&self, config: RigctldConfig, wait: Duration) -> RigctldStatus {
        let shared = &self.handle.shared;
        shared.stop();
        let generation = {
            let mut inner = shared.lock();
            inner.generation += 1;
            inner.settled = false;
            inner.status = RigctldStatus {
                state: ManagerState::Starting,
                addr: Some(config.addr()),
                ..RigctldStatus::default()
            };
            inner.generation
        };
        let thread_shared = Arc::clone(shared);
        let policy = self.handle.policy;
        let spawned = thread::Builder::new()
            .name("fathom-rigctld".into())
            .spawn(move || supervise(&thread_shared, generation, &config, policy));
        if let Err(err) = spawned {
            shared.fail(generation, format!("could not start the supervisor: {err}"));
        }
        self.wait_settled(wait)
    }

    /// Stop the rigctld this manager started. One it did not start is left
    /// running.
    pub fn stop(&self) {
        self.handle.shared.stop();
    }

    /// Wait up to `wait` for the first attempt of the current start to
    /// finish, then return the status.
    pub fn wait_settled(&self, wait: Duration) -> RigctldStatus {
        let shared = &self.handle.shared;
        let deadline = Instant::now() + wait;
        let mut inner = shared.lock();
        while !inner.settled {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            inner = shared
                .changed
                .wait_timeout(inner, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        drop(inner);
        self.status()
    }
}

/// The note for a running child, dropped when `run_once` returns, by which
/// time the child has ended.
struct Noted(u16);

impl Noted {
    fn new(port: u16, pid: u32, program: &Path) -> Self {
        crate::leftover::Notes::user().remember(port, pid, program);
        Self(port)
    }
}

impl Drop for Noted {
    fn drop(&mut self) {
        crate::leftover::Notes::user().forget(self.0);
    }
}

enum RunEnd {
    /// Retrying will not help.
    Fatal(String),
    /// It exited and may be started again.
    Exited { healthy_for: Duration },
    /// The manager stopped or moved on.
    Stopped,
}

fn supervise(shared: &Arc<Shared>, generation: u64, config: &RigctldConfig, policy: RestartPolicy) {
    let epoch = stop_epoch();
    let args = match config.args() {
        Ok(args) => args,
        Err(err) => return shared.fail(generation, err),
    };
    let addr = config.addr();
    // A rigctld this program left running after it was killed would
    // otherwise be taken for someone else's, with its old settings.
    if let Some(pid) = crate::leftover::Notes::user().clean(config.port) {
        shared.push_log(
            generation,
            format!("Stopped the rigctld left running earlier (pid {pid})."),
        );
    }
    match probe(addr) {
        Ok(Probe::Free) => {}
        Ok(Probe::Rigctld) => {
            let answer = ask_radio(addr);
            return shared.update(generation, true, |status| {
                status.state = ManagerState::External;
                status.ours = false;
                status.radio_ok = answer.is_ok();
                status.error = answer.err().map(|reply| {
                    format!(
                        "The rigctld already on {addr} answers, but its radio does not ({reply})."
                    )
                });
            });
        }
        Ok(Probe::Other) => {
            return shared.fail(
                generation,
                format!("{addr} is in use by a program that is not rigctld. Pick another port."),
            )
        }
        Err(err) => return shared.fail(generation, err.to_string()),
    }
    let program = match find_rigctld(&config.program) {
        Ok(program) => program,
        Err(err) => return shared.fail(generation, err),
    };
    let version = rigctld_version(&program).ok();
    shared.update(generation, false, |status| {
        status.program = Some(program.display().to_string());
        status.version = version;
    });
    let mut quick_restarts = 0_u32;
    loop {
        match run_once(shared, generation, epoch, &program, &args, config, policy) {
            RunEnd::Stopped => return,
            RunEnd::Fatal(err) => return shared.fail(generation, err),
            RunEnd::Exited { healthy_for } => {
                if healthy_for >= policy.healthy {
                    quick_restarts = 0;
                }
            }
        }
        if stop_epoch() != epoch {
            return shared.update(generation, true, |status| {
                status.state = ManagerState::Off;
                status.pid = None;
            });
        }
        let delay = policy.delay(quick_restarts);
        quick_restarts = quick_restarts.saturating_add(1);
        shared.update(generation, false, |status| {
            status.state = ManagerState::Restarting;
            status.restarts += 1;
            status.pid = None;
        });
        let until = Instant::now() + delay;
        while Instant::now() < until {
            if !shared.current(generation) || stop_epoch() != epoch {
                return;
            }
            thread::sleep(Duration::from_millis(20).min(delay));
        }
    }
}

fn run_once(
    shared: &Arc<Shared>,
    generation: u64,
    epoch: u64,
    program: &Path,
    args: &[String],
    config: &RigctldConfig,
    policy: RestartPolicy,
) -> RunEnd {
    let addr = config.addr();
    let device = config.device.as_str();
    let mut start = command(program);
    start
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let spawned = crate::leftover::spawn(start);
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => return RunEnd::Fatal(format!("could not start {}: {err}", program.display())),
    };
    let pid = child.id();
    let _note = Noted::new(config.port, pid, program);
    let stderr = child.stderr.take();
    let slot = register(child);
    {
        let mut inner = shared.lock();
        if inner.generation != generation {
            drop(inner);
            unregister(&slot);
            return RunEnd::Stopped;
        }
        inner.status.ours = true;
        inner.status.pid = Some(pid);
        inner.child = Some(Arc::clone(&slot));
    }
    // The reader ends when the child's stderr closes, which is when it exits.
    let reader = stderr.map(|stderr| {
        let shared = Arc::clone(shared);
        thread::Builder::new()
            .name("fathom-rigctld-log".into())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let line = line.trim_end().to_string();
                    if !line.is_empty() {
                        shared.push_log(generation, line);
                    }
                }
            })
    });
    let started = Instant::now();
    let mut listening = false;
    let mut explained = false;
    let end = loop {
        if !shared.current(generation) {
            kill(&slot);
            break RunEnd::Stopped;
        }
        let exited = {
            let mut guard = slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.as_mut().map(std::process::Child::try_wait) {
                // Taken by stop_all or stop: it is gone.
                None => Some("stopped".to_string()),
                Some(Ok(Some(status))) => Some(status.to_string()),
                Some(Ok(None)) => None,
                Some(Err(err)) => Some(err.to_string()),
            }
        };
        if let Some(code) = exited {
            if let Some(Ok(reader)) = reader {
                let _ = reader.join();
            }
            let log = shared.log();
            if !shared.current(generation) || stop_epoch() != epoch {
                unregister(&slot);
                return RunEnd::Stopped;
            }
            let reason = explain_failure(&log, device).unwrap_or_else(|| {
                format!(
                    "rigctld stopped ({code}). {}",
                    log.last().cloned().unwrap_or_default()
                )
                .trim()
                .to_string()
            });
            unregister(&slot);
            if !listening && is_setup_error(&log) {
                return RunEnd::Fatal(reason);
            }
            shared.update(generation, true, |status| {
                status.error = Some(reason);
                status.radio_ok = false;
            });
            let healthy_for = if listening {
                started.elapsed()
            } else {
                Duration::ZERO
            };
            return RunEnd::Exited { healthy_for };
        }
        if !listening && matches!(probe(addr), Ok(Probe::Rigctld)) {
            listening = true;
            let answer = ask_radio(addr);
            let log = shared.log();
            shared.update(generation, true, |status| {
                status.state = ManagerState::Running;
                status.radio_ok = answer.is_ok();
                status.error = answer.err().map(|reply| {
                    explain_failure(&log, device).unwrap_or_else(|| {
                        format!("rigctld is running, but the radio is not responding ({reply}). Check that it is on, the model, the port and the baud rate.")
                    })
                });
            });
        }
        if !listening && !explained && started.elapsed() > policy.explain_after {
            // Still opening the radio: say why while it keeps trying.
            if let Some(reason) = explain_failure(&shared.log(), device) {
                explained = true;
                shared.update(generation, true, |status| status.error = Some(reason));
            }
        }
        thread::sleep(Duration::from_millis(50));
    };
    unregister(&slot);
    end
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::rigctld::fake::FakeRigctld;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn fast() -> RestartPolicy {
        RestartPolicy {
            first: Duration::from_millis(50),
            max: Duration::from_millis(200),
            healthy: Duration::from_secs(60),
            explain_after: Duration::from_millis(200),
        }
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// A directory holding a `rigctld` that runs `body` for anything but
    /// `--version`. It is removed when dropped.
    struct Program {
        dir: PathBuf,
    }

    impl Program {
        fn new(name: &str, body: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "fathom-rig-{name}-{}-{}",
                std::process::id(),
                free_port()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("rigctld");
            std::fs::write(
                &path,
                format!(
                    "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'rigctld Hamlib 4.5.5'; exit 0; fi\n{body}\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            Self { dir }
        }

        /// Runs the fake rigctld example, built by `cargo test`.
        fn serving() -> Option<Self> {
            let exe = std::env::current_exe().ok()?;
            let fake = exe.parent()?.parent()?.join("examples/fake_rigctld");
            if !fake.is_file() {
                eprintln!("skipped: {} is not built", fake.display());
                return None;
            }
            Some(Self::new(
                "serve",
                &format!("exec '{}' \"$@\"", fake.display()),
            ))
        }

        fn config(&self, port: u16) -> RigctldConfig {
            RigctldConfig {
                program: self.dir.join("rigctld").display().to_string(),
                port,
                ..RigctldConfig::default()
            }
        }
    }

    impl Drop for Program {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn wait_for(manager: &RigctldManager, check: impl Fn(&RigctldStatus) -> bool) -> RigctldStatus {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let status = manager.status();
            if check(&status) {
                return status;
            }
            assert!(Instant::now() < deadline, "{status:?}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn nothing_starts_until_asked() {
        let manager = RigctldManager::new();
        assert_eq!(manager.status().state, ManagerState::Off);
    }

    #[test]
    fn starts_answers_restarts_and_stops() {
        let Some(program) = Program::serving() else {
            return;
        };
        let port = free_port();
        let manager = RigctldManager::with_policy(fast());
        let status = manager.start(program.config(port), Duration::from_secs(10));
        assert_eq!(status.state, ManagerState::Running, "{status:?}");
        assert!(status.ours && status.radio_ok);
        assert_eq!(status.version.as_deref(), Some("rigctld Hamlib 4.5.5"));
        let addr = status.addr.unwrap();
        assert!(addr.ip().is_loopback());
        assert_eq!(ask_radio(addr), Ok(14_100_000));

        // Kill it from outside: the supervisor starts another.
        let first = status.pid.unwrap();
        let _ = std::process::Command::new("kill")
            .arg(first.to_string())
            .status();
        let back = wait_for(&manager, |status| {
            status.state == ManagerState::Running && status.pid.is_some_and(|pid| pid != first)
        });
        assert!(back.restarts >= 1);

        manager.stop();
        assert_eq!(manager.status().state, ManagerState::Off);
        let deadline = Instant::now() + Duration::from_secs(5);
        while probe(addr).unwrap() != Probe::Free {
            assert!(Instant::now() < deadline, "rigctld still answers");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_rigctld_already_running_is_used_and_left_alone() {
        let fake = FakeRigctld::start();
        let program = Program::new("unused", "exit 3");
        let manager = RigctldManager::with_policy(fast());
        let status = manager.start(program.config(fake.addr().port()), Duration::from_secs(5));
        assert_eq!(status.state, ManagerState::External);
        assert!(!status.ours && status.radio_ok);
        manager.stop();
        assert_eq!(ask_radio(fake.addr()), Ok(14_100_000));
        assert!(fake.state().commands.iter().all(|line| line == "f"));
    }

    #[test]
    fn a_port_held_by_something_else_is_refused() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.write_all(b"HTTP/1.0 400 Bad Request\r\n\r\n");
            }
        });
        let program = Program::new("held", "exit 3");
        let manager = RigctldManager::with_policy(fast());
        let status = manager.start(program.config(port), Duration::from_secs(5));
        assert_eq!(status.state, ManagerState::Failed);
        assert!(status.error.unwrap().contains("not rigctld"));
    }

    #[test]
    fn an_unknown_model_fails_without_retrying() {
        let program = Program::new(
            "model",
            "echo 'rig_init: unknown rig num 99999' >&2; exit 2",
        );
        let manager = RigctldManager::with_policy(fast());
        let status = manager.start(program.config(free_port()), Duration::from_secs(5));
        assert_eq!(status.state, ManagerState::Failed, "{status:?}");
        assert!(status.error.unwrap().contains("no such radio model"));
        thread::sleep(Duration::from_millis(300));
        assert_eq!(manager.status().restarts, 0);
    }

    #[test]
    fn a_radio_that_does_not_answer_is_explained_and_retried() {
        let program = Program::new(
            "timeout",
            "echo 'rig_open: error = Communication timed out' >&2; exit 1",
        );
        let manager = RigctldManager::with_policy(fast());
        let mut config = program.config(free_port());
        config.device = "/dev/ttyUSB7".into();
        let status = manager.start(config, Duration::from_secs(5));
        let error = status.error.unwrap();
        assert!(
            error.contains("/dev/ttyUSB7") && error.contains("not responding"),
            "{error}"
        );
        wait_for(&manager, |status| status.restarts >= 2);
        manager.stop();
        let restarts = manager.status().restarts;
        thread::sleep(Duration::from_millis(300));
        assert_eq!(manager.status().restarts, restarts);
    }

    #[test]
    fn a_program_that_is_not_rigctld_is_never_started() {
        let manager = RigctldManager::with_policy(fast());
        let config = RigctldConfig {
            program: "/bin/sh".into(),
            port: free_port(),
            ..RigctldConfig::default()
        };
        let status = manager.start(config, Duration::from_secs(5));
        assert_eq!(status.state, ManagerState::Failed);
        assert!(status.error.unwrap().contains("not rigctld"));
    }

    #[test]
    fn probing_refuses_a_public_address() {
        assert!(probe("192.0.2.1:4532".parse().unwrap()).is_err());
        assert!(ask_radio("192.0.2.1:4532".parse().unwrap()).is_err());
    }

    #[test]
    fn failures_are_explained_in_words() {
        let log = |line: &str| vec![line.to_string()];
        let busy = explain_failure(&log("serial_open: Device or resource busy"), "/dev/ttyUSB0");
        assert!(busy.unwrap().contains("busy"));
        let denied = explain_failure(&log("open: Permission denied"), "");
        assert!(denied.unwrap().contains("the radio's port"));
        let missing = explain_failure(
            &log("serial_open: Unable to open /dev/ttyUSB9: No such file or directory"),
            "/dev/ttyUSB9",
        );
        assert!(missing.unwrap().contains("was not found"));
        assert!(explain_failure(&log("radio error 22"), "").is_none());
        assert!(is_setup_error(&log("bind: Address already in use")));
        assert!(!is_setup_error(&log("Communication timed out")));
    }

    #[test]
    fn restart_waits_double_to_the_limit() {
        let policy = RestartPolicy {
            first: Duration::from_secs(1),
            max: Duration::from_secs(30),
            ..RestartPolicy::default()
        };
        let waits: Vec<u64> = (0..7).map(|n| policy.delay(n).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30]);
        assert_eq!(policy.delay(u32::MAX).as_secs(), 30);
    }
}
