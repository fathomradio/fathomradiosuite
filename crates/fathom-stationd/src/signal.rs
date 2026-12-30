// SPDX-License-Identifier: GPL-2.0-or-later

#![allow(unsafe_code)]

//! Stop the station and release the transmitter on SIGINT and SIGTERM.
//!
//! The handler only writes one byte to a pipe. A normal thread reads that
//! byte, calls [`fathom_rig::shutdown`], and asks the accept loop to return.

use std::io;
#[cfg(unix)]
use std::sync::atomic::AtomicI32;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(unix)]
use std::thread;

#[cfg(unix)]
static WRITE_FD: AtomicI32 = AtomicI32::new(-1);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn handle_signal(_signal: i32) {
    let fd = WRITE_FD.load(Ordering::Relaxed);
    if fd < 0 {
        return;
    }
    let byte = [1u8];
    // SAFETY: `fd` is the write end of a pipe this module created, or -1.
    // `write` of one byte is async-signal-safe.
    unsafe {
        libc::write(fd, byte.as_ptr().cast(), 1);
    }
}

/// Whether a signal has asked the station to stop.
#[must_use]
pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Release every transmitter this process keyed and stop the station, as the
/// signals do.
pub(crate) fn stop() {
    fathom_rig::shutdown();
    STOP.store(true, Ordering::SeqCst);
}

/// Arm the panic hook and, on Unix, SIGINT and SIGTERM.
///
/// A second call does nothing. The signal thread releases every transmitter
/// this process keyed and sets [`stop_requested`].
///
/// # Errors
///
/// The pipe or the signal thread could not be created.
pub fn install() -> io::Result<()> {
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    fathom_rig::release_on_panic();
    #[cfg(unix)]
    install_signals()?;
    Ok(())
}

#[cfg(unix)]
fn install_signals() -> io::Result<()> {
    let mut pipes = [0i32; 2];
    // SAFETY: `pipes` is a two-int buffer, which is what `pipe` writes.
    let rc = unsafe { libc::pipe(pipes.as_mut_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    WRITE_FD.store(pipes[1], Ordering::Relaxed);
    register(libc::SIGINT);
    register(libc::SIGTERM);
    let read_fd = pipes[0];
    thread::Builder::new()
        .name("station-stop".into())
        .spawn(move || {
            let mut byte = [0u8; 1];
            loop {
                // SAFETY: `read_fd` is the read end of the pipe created above.
                let n = unsafe { libc::read(read_fd, byte.as_mut_ptr().cast(), 1) };
                if n <= 0 {
                    break;
                }
                stop();
            }
        })
        .map_err(io::Error::other)?;
    Ok(())
}

#[cfg(unix)]
fn register(signal: i32) {
    // SAFETY: `handle_signal` is async-signal-safe (one `write`). `sigaction`
    // is given a fully zeroed `sigaction` plus that handler.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handle_signal as *const () as usize;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(signal, &action, std::ptr::null_mut());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_handler_writes_one_byte_and_does_not_key() {
        let mut pipes = [0i32; 2];
        // SAFETY: test-only pipe, closed before the test returns.
        let rc = unsafe { libc::pipe(pipes.as_mut_ptr()) };
        assert_eq!(rc, 0);
        let previous = WRITE_FD.swap(pipes[1], Ordering::Relaxed);
        handle_signal(0);
        let mut byte = [0u8; 1];
        // SAFETY: the write end was just given one byte by the handler.
        let n = unsafe { libc::read(pipes[0], byte.as_mut_ptr().cast(), 1) };
        WRITE_FD.store(previous, Ordering::Relaxed);
        unsafe {
            libc::close(pipes[0]);
            libc::close(pipes[1]);
        }
        assert_eq!(n, 1);
        assert_eq!(byte[0], 1);
    }
}
