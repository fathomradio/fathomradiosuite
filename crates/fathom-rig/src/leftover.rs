// SPDX-License-Identifier: GPL-2.0-or-later

//! Keep a started `rigctld` from outliving this process.
//!
//! Drop, the panic hook and SIGINT/SIGTERM already stop it (see
//! [`crate::shutdown`]). This module covers a process that ends without
//! running any of those, such as one killed with SIGKILL, using each
//! platform's own mechanism, and a note on disk as the backstop:
//!
//! * **Linux.** The child asks the kernel for SIGTERM when its parent dies
//!   (`prctl(PR_SET_PDEATHSIG)`). The signal follows the thread that forked
//!   the child, so every child is started from one thread that lives as long
//!   as the process. If the parent died before the request took effect, the
//!   child sees a new parent and refuses to start.
//! * **Windows.** The child joins a job object created with
//!   `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. Only this process holds the job's
//!   handle, so when the process ends for any reason the job closes and the
//!   system ends the child.
//! * **Every platform, and the only means on macOS.** A note per port
//!   records the child's pid, its program and the pid of the process that
//!   started it. The next start on that port stops the child when its
//!   starter is gone and the process is still a `rigctld` serving that port.
//!   A rigctld someone else started is never touched.
//!
//! This is the one module in the crate besides the Hamlib loader that uses
//! `unsafe`: a handful of system calls, each with its reason beside it.

#![allow(unsafe_code)]

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// Start `command` tied to this process, as the module documentation says.
///
/// # Errors
///
/// The program could not be started, or on Linux this process's spawning
/// thread is gone.
pub(crate) fn spawn(command: Command) -> io::Result<Child> {
    let child = platform::spawn(command)?;
    platform::tie(&child);
    Ok(child)
}

/// The notes of one folder.
#[derive(Clone, Debug)]
pub(crate) struct Notes {
    dir: Option<PathBuf>,
}

impl Notes {
    /// The per-user folder: `FATHOM_STATE_DIR` when set, else the runtime
    /// or state folder of the platform.
    pub(crate) fn user() -> Self {
        Self { dir: user_dir() }
    }

    #[cfg(all(test, unix))]
    fn at(dir: PathBuf) -> Self {
        Self { dir: Some(dir) }
    }

    fn file(&self, port: u16) -> Option<PathBuf> {
        self.dir
            .as_ref()
            .map(|dir| dir.join(format!("rigctld-{port}.pid")))
    }

    /// Note that `pid`, running `program`, serves `port` for this process.
    pub(crate) fn remember(&self, port: u16, pid: u32, program: &Path) {
        let Some(path) = self.file(port) else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let owner = std::process::id();
        let _ = std::fs::write(path, format!("{pid}\n{}\n{owner}\n", program.display()));
    }

    /// Drop the note for `port`.
    pub(crate) fn forget(&self, port: u16) {
        if let Some(path) = self.file(port) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// The pid of a rigctld left on `port` by a process that has ended.
    /// One whose starter still runs (this process or another) is not a
    /// leftover.
    fn find(&self, port: u16) -> Option<u32> {
        let text = std::fs::read_to_string(self.file(port)?).ok()?;
        let mut lines = text.lines();
        let pid: u32 = lines.next()?.trim().parse().ok()?;
        let owner: u32 = lines.nth(1)?.trim().parse().ok()?;
        if owner == std::process::id() || platform::is_running(owner) {
            return None;
        }
        (pid != 0 && pid != std::process::id() && platform::is_rigctld_for(pid, port))
            .then_some(pid)
    }

    /// Stop a rigctld left on `port` by an ended process, and drop a note
    /// whose starter is gone. Returns the pid stopped.
    pub(crate) fn clean(&self, port: u16) -> Option<u32> {
        let stale = self.file(port).and_then(|path| {
            let text = std::fs::read_to_string(path).ok()?;
            let owner: u32 = text.lines().nth(2)?.trim().parse().ok()?;
            Some(owner != std::process::id() && !platform::is_running(owner))
        });
        let pid = self.find(port);
        if let Some(pid) = pid {
            platform::stop(pid);
        }
        if pid.is_some() || stale == Some(true) {
            self.forget(port);
        }
        pid
    }
}

fn user_dir() -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if let Some(dir) = env("FATHOM_STATE_DIR") {
        return Some(PathBuf::from(dir));
    }
    if cfg!(windows) {
        return env("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Fathom"));
    }
    if cfg!(target_os = "macos") {
        return env("HOME").map(|home| PathBuf::from(home).join("Library/Caches/Fathom"));
    }
    env("XDG_RUNTIME_DIR")
        .map(|dir| PathBuf::from(dir).join("fathom"))
        .or_else(|| env("HOME").map(|home| PathBuf::from(home).join(".local/state/fathom")))
}

/// The arguments are a rigctld listening on `port`.
#[cfg_attr(windows, allow(dead_code))]
fn matches_rigctld(args: &[String], port: u16) -> bool {
    let Some(program) = args.first() else {
        return false;
    };
    let port = port.to_string();
    crate::rigctld::is_rigctld(Path::new(program))
        && args
            .windows(2)
            .any(|pair| pair[0] == "-t" && pair[1] == port)
}

#[cfg(target_os = "linux")]
mod platform {
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Mutex, OnceLock};
    use std::thread;

    type Job = (Command, Sender<io::Result<Child>>);

    /// The thread every child is forked from. It never ends, so the
    /// parent-death signal fires only when the process does.
    fn spawner() -> &'static Mutex<Sender<Job>> {
        static SPAWNER: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
        SPAWNER.get_or_init(|| {
            let (jobs, rx) = mpsc::channel::<Job>();
            thread::Builder::new()
                .name("fathom-rig-spawn".into())
                .spawn(move || {
                    for (mut command, reply) in rx {
                        let _ = reply.send(command.spawn());
                    }
                })
                .expect("spawner thread");
            Mutex::new(jobs)
        })
    }

    pub(super) fn spawn(mut command: Command) -> io::Result<Child> {
        let parent = i32::try_from(std::process::id()).unwrap_or(0);
        // SAFETY: the closure runs in the child between fork and exec, where
        // only async-signal-safe calls are allowed. prctl and getppid are,
        // and building an io::Error from an error number does not allocate.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(io::Error::last_os_error());
                }
                // The parent died before the request: do not run orphaned.
                if libc::getppid() != parent {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
        let (reply, answer) = mpsc::channel();
        spawner()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send((command, reply))
            .map_err(|_| io::Error::other("the rigctld spawner thread is gone"))?;
        answer
            .recv()
            .map_err(|_| io::Error::other("the rigctld spawner thread is gone"))?
    }

    pub(super) fn tie(_child: &Child) {}

    pub(super) fn is_running(pid: u32) -> bool {
        super::unix::is_running(pid)
    }

    pub(super) fn is_rigctld_for(pid: u32, port: u16) -> bool {
        let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            return false;
        };
        let args: Vec<String> = raw
            .split(|byte| *byte == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect();
        super::matches_rigctld(&args, port)
    }

    pub(super) fn stop(pid: u32) {
        super::unix::stop(pid);
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
mod platform {
    use std::io;
    use std::process::{Child, Command};

    pub(super) fn spawn(mut command: Command) -> io::Result<Child> {
        command.spawn()
    }

    /// No kernel mechanism ties an unmodified child to its parent here;
    /// the note on disk is the backstop.
    pub(super) fn tie(_child: &Child) {}

    pub(super) fn is_running(pid: u32) -> bool {
        super::unix::is_running(pid)
    }

    pub(super) fn is_rigctld_for(pid: u32, port: u16) -> bool {
        let Ok(out) = Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "command="])
            .output()
        else {
            return false;
        };
        let line = String::from_utf8_lossy(&out.stdout);
        let args: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        super::matches_rigctld(&args, port)
    }

    pub(super) fn stop(pid: u32) {
        super::unix::stop(pid);
    }
}

#[cfg(unix)]
mod unix {
    use std::time::Duration;

    pub(super) fn is_running(pid: u32) -> bool {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        if pid <= 0 {
            return false;
        }
        // SAFETY: signal 0 delivers nothing; it only asks whether the
        // process exists. EPERM means it exists but belongs to someone else.
        let rc = unsafe { libc::kill(pid, 0) };
        rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }

    /// SIGTERM, then SIGKILL after two seconds.
    pub(super) fn stop(pid: u32) {
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return;
        };
        if pid <= 0 {
            return;
        }
        // SAFETY: kill(2) on a pid checked to be a leftover rigctld of ours.
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(100));
            if !is_running(u32::try_from(pid).unwrap_or(0)) {
                return;
            }
        }
        // SAFETY: as above.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use std::process::{Child, Command};
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };

    pub(super) fn spawn(mut command: Command) -> io::Result<Child> {
        command.spawn()
    }

    /// The job, held open for the life of the process. Zero when it could
    /// not be made.
    fn job() -> usize {
        static JOB: OnceLock<usize> = OnceLock::new();
        *JOB.get_or_init(|| {
            // SAFETY: creates an unnamed job object owned by this process and
            // sets its limit from a zeroed, then filled, plain C struct. The
            // handle is never closed; the system closes it when the process
            // ends, which is what ends the job's processes.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return 0;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&info).cast(),
                    u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                        .unwrap_or(0),
                );
                if ok == 0 {
                    CloseHandle(job);
                    return 0;
                }
                job as usize
            }
        })
    }

    pub(super) fn tie(child: &Child) {
        let job = job();
        if job == 0 {
            return;
        }
        // SAFETY: the job handle lives for the process, and the child's
        // handle is valid while `child` is borrowed.
        unsafe {
            AssignProcessToJobObject(job as HANDLE, child.as_raw_handle() as HANDLE);
        }
    }

    /// A process handle closed on drop.
    struct Process(HANDLE);

    impl Process {
        fn open(access: u32, pid: u32) -> Option<Self> {
            // SAFETY: OpenProcess has no preconditions; a null result is
            // checked before use.
            let handle = unsafe { OpenProcess(access, 0, pid) };
            (!handle.is_null()).then_some(Self(handle))
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // SAFETY: the handle was opened by `open` and is closed once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub(super) fn is_running(pid: u32) -> bool {
        let Some(process) = Process::open(PROCESS_SYNCHRONIZE, pid) else {
            return false;
        };
        // SAFETY: a zero-wait on a valid process handle.
        unsafe { WaitForSingleObject(process.0, 0) == WAIT_TIMEOUT }
    }

    /// Windows does not show another process's arguments without more
    /// access, so the program name decides.
    pub(super) fn is_rigctld_for(pid: u32, _port: u16) -> bool {
        let Some(process) = Process::open(PROCESS_QUERY_LIMITED_INFORMATION, pid) else {
            return false;
        };
        let mut buf = [0_u16; 1024];
        let mut len = u32::try_from(buf.len()).unwrap_or(0);
        // SAFETY: the buffer and its length describe valid memory.
        let ok = unsafe { QueryFullProcessImageNameW(process.0, 0, buf.as_mut_ptr(), &mut len) };
        let len = usize::try_from(len).unwrap_or(0).min(buf.len());
        ok != 0 && crate::rigctld::is_rigctld(Path::new(&String::from_utf16_lossy(&buf[..len])))
    }

    pub(super) fn stop(pid: u32) {
        let Some(process) = Process::open(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, pid) else {
            return;
        };
        // SAFETY: valid handle with terminate and synchronize access.
        unsafe {
            TerminateProcess(process.0, 1);
            WaitForSingleObject(process.0, 3000);
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    use std::io;
    use std::process::{Child, Command};

    pub(super) fn spawn(mut command: Command) -> io::Result<Child> {
        command.spawn()
    }
    pub(super) fn tie(_child: &Child) {}
    pub(super) fn is_running(_pid: u32) -> bool {
        true
    }
    pub(super) fn is_rigctld_for(_pid: u32, _port: u16) -> bool {
        false
    }
    pub(super) fn stop(_pid: u32) {}
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fathom-leftover-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The path a stand-in rigctld reports as its program.
    fn sleeper(dir: &Path) -> PathBuf {
        dir.join("rigctld")
    }

    /// A shell that waits, with `program` as its argv[0] and `args` after,
    /// so its command line reads like a rigctld's.
    fn stand_in(program: &Path, args: &[&str]) -> Child {
        use std::os::unix::process::CommandExt;
        Command::new("/bin/sh")
            .arg0(program)
            .args(["-c", "sleep 30; true", "rigctld"])
            .args(args)
            .spawn()
            .unwrap()
    }

    fn gone(pid: u32) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while platform::is_running(pid) {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// A pid that is not running: a child that has been reaped.
    fn ended_pid() -> u32 {
        let mut child = Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        pid
    }

    #[test]
    fn only_a_rigctld_on_the_same_port_matches() {
        let args = |text: &str| text.split(' ').map(str::to_string).collect::<Vec<_>>();
        assert!(matches_rigctld(
            &args("/usr/bin/rigctld -m 1 -T 127.0.0.1 -t 4570"),
            4570
        ));
        assert!(!matches_rigctld(
            &args("/usr/bin/rigctld -m 1 -T 127.0.0.1 -t 4571"),
            4570
        ));
        assert!(!matches_rigctld(&args("/usr/bin/sleep -t 4570"), 4570));
        assert!(!matches_rigctld(&[], 4570));
    }

    #[test]
    fn a_leftover_from_an_ended_process_is_stopped() {
        let dir = temp("left");
        let program = sleeper(&dir);
        let mut child = stand_in(&program, &["-m", "1", "-T", "127.0.0.1", "-t", "4599"]);
        let pid = child.id();
        let notes = Notes::at(dir.join("state"));
        let owner = ended_pid();
        std::fs::create_dir_all(dir.join("state")).unwrap();
        std::fs::write(
            dir.join("state/rigctld-4599.pid"),
            format!("{pid}\n{}\n{owner}\n", program.display()),
        )
        .unwrap();
        let reaper = std::thread::spawn(move || child.wait());
        assert_eq!(notes.clean(4599), Some(pid));
        assert!(gone(pid));
        let _ = reaper.join();
        assert!(!dir.join("state/rigctld-4599.pid").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ours_and_strangers_are_left_alone() {
        let dir = temp("ours");
        let program = sleeper(&dir);
        let notes = Notes::at(dir.join("state"));
        let mut child = stand_in(&program, &["-m", "1", "-t", "4598"]);
        // Noted by this process, which still runs: not a leftover.
        notes.remember(4598, child.id(), &program);
        assert_eq!(notes.clean(4598), None);
        assert!(platform::is_running(child.id()));

        // Noted for another port: the command line does not match.
        let owner = ended_pid();
        std::fs::write(
            dir.join("state/rigctld-4597.pid"),
            format!("{}\n{}\n{owner}\n", child.id(), program.display()),
        )
        .unwrap();
        assert_eq!(notes.clean(4597), None);
        assert!(platform::is_running(child.id()));
        // The note of an ended starter goes, even when nothing was stopped.
        assert!(!dir.join("state/rigctld-4597.pid").exists());

        child.kill().unwrap();
        child.wait().unwrap();
        notes.forget(4598);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_child_ends_with_the_process_that_started_it() {
        // A helper process starts the child through `spawn` and is then
        // killed with SIGKILL, so none of its cleanup runs.
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        if std::env::var_os("FATHOM_LEFTOVER_CHILD").is_some() {
            let mut command = Command::new("sleep");
            command.arg("30");
            // Never waited for: this helper is killed with the child running.
            #[allow(clippy::zombie_processes)]
            let child = spawn(command).unwrap();
            println!("child-pid={}", child.id());
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        let mut helper = Command::new(exe)
            .args([
                "--exact",
                "leftover::tests::a_child_ends_with_the_process_that_started_it",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("FATHOM_LEFTOVER_CHILD", "1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = std::io::BufReader::new(helper.stdout.take().unwrap());
        let pid = loop {
            let mut line = String::new();
            assert!(
                std::io::BufRead::read_line(&mut out, &mut line).unwrap() > 0,
                "the helper ended without starting a child"
            );
            // libtest prints its own prefix on the same line.
            if let Some(pid) = line
                .split("child-pid=")
                .nth(1)
                .and_then(|rest| rest.trim().parse::<u32>().ok())
            {
                break pid;
            }
        };
        assert!(platform::is_running(pid));
        helper.kill().unwrap();
        helper.wait().unwrap();
        assert!(gone(pid), "the child outlived its killed parent");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn spawning_from_a_short_thread_does_not_end_the_child() {
        let child = std::thread::spawn(|| {
            let mut command = Command::new("sleep");
            command.arg("30");
            spawn(command).unwrap()
        })
        .join()
        .unwrap();
        // The thread that asked has ended; the child keeps running.
        std::thread::sleep(Duration::from_millis(200));
        let mut child = child;
        assert!(child.try_wait().unwrap().is_none());
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
