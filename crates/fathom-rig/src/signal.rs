// SPDX-License-Identifier: GPL-2.0-or-later

#![allow(unsafe_code)]

//! Release the transmitter when the process is told to end.
//!
//! On Unix that is SIGINT, SIGTERM and SIGHUP, which a closed terminal sends.
//! The handler only writes one byte to a pipe. A normal thread reads that
//! byte and calls [`crate::shutdown`]. The handler does not take a lock.
//!
//! On Windows it is Ctrl-C, Ctrl-Break and a closed console, which the system
//! tells on a thread of its own.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static INSTALLED: AtomicBool = AtomicBool::new(false);
/// What a program that was sending has to notice it and to finish.
const GRACE: Duration = Duration::from_secs(3);

/// What follows once the transmitters are released.
#[derive(Clone, Copy)]
enum Then {
    /// The process ends as it would have without this module.
    End,
    /// The program is told, and ends by itself.
    Tell(fn()),
}

/// Arm the panic hook, and release every transmitter when the process is told
/// to end.
///
/// The process then ends as it would have without this. One that was keyed
/// gets three seconds before that, in which its transmission ends by itself.
/// A second call does nothing.
pub fn install_tx_release() {
    let _ = install(Then::End);
}

/// Arm the panic hook, and call `then` when the process is told to end, after
/// every transmitter was released. The process does not end by itself.
///
/// A second call does nothing.
///
/// # Errors
///
/// The system did not take the handler.
pub fn on_stop(then: fn()) -> io::Result<()> {
    install(Then::Tell(then))
}

fn install(then: Then) -> io::Result<()> {
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    crate::release_on_panic();
    #[cfg(any(unix, windows))]
    platform::install(then)?;
    #[cfg(not(any(unix, windows)))]
    let _ = then;
    Ok(())
}

/// Release every transmitter. Whether one was keyed.
#[cfg(any(unix, windows))]
fn release() -> bool {
    let keyed = crate::ptt::any_keyed();
    crate::shutdown();
    keyed
}

#[cfg(unix)]
mod platform {
    use std::io;
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::thread;

    use super::{Then, GRACE};

    static WRITE_FD: AtomicI32 = AtomicI32::new(-1);

    extern "C" fn handle_signal(signal: i32) {
        let fd = WRITE_FD.load(Ordering::Relaxed);
        if fd < 0 {
            return;
        }
        let byte = [signal as u8];
        // SAFETY: `fd` is the write end of a pipe this module created, or -1.
        // `write` of one byte is async-signal-safe.
        unsafe {
            libc::write(fd, byte.as_ptr().cast(), 1);
        }
    }

    pub(super) fn install(then: Then) -> io::Result<()> {
        let mut pipes = [0i32; 2];
        // SAFETY: `pipes` is a two-int buffer, which is what `pipe` writes.
        let rc = unsafe { libc::pipe(pipes.as_mut_ptr()) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        WRITE_FD.store(pipes[1], Ordering::Relaxed);
        let before = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP].map(|s| (s, register(s)));
        let read_fd = pipes[0];
        thread::Builder::new()
            .name("tx-release".into())
            .spawn(move || {
                let mut byte = [0u8; 1];
                loop {
                    // SAFETY: `read_fd` is the read end of the pipe created above.
                    let n = unsafe { libc::read(read_fd, byte.as_mut_ptr().cast(), 1) };
                    if n <= 0 {
                        break;
                    }
                    let keyed = super::release();
                    match then {
                        Then::Tell(tell) => tell(),
                        Then::End => {
                            if keyed {
                                thread::sleep(GRACE);
                            }
                            let signal = i32::from(byte[0]);
                            if let Some((_, old)) = before.iter().find(|(s, _)| *s == signal) {
                                pass_on(signal, old);
                            }
                        }
                    }
                }
            })?;
        Ok(())
    }

    /// Catch `signal`. Returns what it did before. A hangup that the process
    /// was started to ignore, as by `nohup`, stays ignored.
    fn register(signal: i32) -> libc::sigaction {
        // SAFETY: `handle_signal` is async-signal-safe (one `write`). `sigaction`
        // is given a fully zeroed `sigaction` plus that handler.
        unsafe {
            let mut old: libc::sigaction = std::mem::zeroed();
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handle_signal as *const () as usize;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(signal, &action, &mut old);
            if signal == libc::SIGHUP && old.sa_sigaction == libc::SIG_IGN {
                libc::sigaction(signal, &old, std::ptr::null_mut());
            }
            old
        }
    }

    /// Do with `signal` what the process did before this module caught it.
    fn pass_on(signal: i32, old: &libc::sigaction) {
        // SAFETY: `old` came from `sigaction`, and the signal goes to this
        // process.
        unsafe {
            libc::sigaction(signal, old, std::ptr::null_mut());
            libc::kill(libc::getpid(), signal);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_handler_writes_one_byte_and_does_not_key() {
            let mut pipes = [0i32; 2];
            // SAFETY: test-only pipe, closed before the test returns.
            let rc = unsafe { libc::pipe(pipes.as_mut_ptr()) };
            assert_eq!(rc, 0);
            let previous = WRITE_FD.swap(pipes[1], Ordering::Relaxed);
            handle_signal(15);
            let mut byte = [0u8; 1];
            // SAFETY: the write end was just given one byte by the handler.
            let n = unsafe { libc::read(pipes[0], byte.as_mut_ptr().cast(), 1) };
            WRITE_FD.store(previous, Ordering::Relaxed);
            unsafe {
                libc::close(pipes[0]);
                libc::close(pipes[1]);
            }
            assert_eq!(n, 1);
            assert_eq!(byte[0], 15);
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::io;
    use std::sync::OnceLock;
    use std::thread;

    use windows_sys::core::BOOL;
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    use super::{Then, GRACE};

    static THEN: OnceLock<Then> = OnceLock::new();

    /// The system calls this on a thread of its own, so it may take locks. It
    /// ends the process when this returns false, and after a closed console
    /// in any case.
    unsafe extern "system" fn told(_event: u32) -> BOOL {
        let keyed = super::release();
        match THEN.get() {
            Some(Then::Tell(tell)) => {
                tell();
                thread::sleep(GRACE);
                1
            }
            _ => {
                if keyed {
                    thread::sleep(GRACE);
                }
                0
            }
        }
    }

    pub(super) fn install(then: Then) -> io::Result<()> {
        let _ = THEN.set(then);
        // SAFETY: `told` has the signature the system asks for and lives as
        // long as the process.
        if unsafe { SetConsoleCtrlHandler(Some(told), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
