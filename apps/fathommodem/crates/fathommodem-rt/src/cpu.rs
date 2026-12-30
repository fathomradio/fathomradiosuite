// SPDX-License-Identifier: GPL-2.0-or-later

//! CPU time used by the calling thread.

use std::time::Duration;

/// CPU time the calling thread has used so far, or `None` where the OS
/// does not report it.
///
/// On Linux this reads the scheduler's nanosecond run time for the
/// thread, or the user and system tick counts when that is missing.
/// Other systems return `None` for now, and reports fall back to the
/// busy time each stage measures itself.
#[must_use]
pub fn thread_cpu_time() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    {
        linux::schedstat().or_else(linux::stat)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;
    use std::time::Duration;

    /// Clock ticks per second in `/proc` tick counts: 100 on x86-64 and
    /// aarch64, the targets FathomModem supports.
    const TICKS_PER_SECOND: u64 = 100;

    pub(super) fn schedstat() -> Option<Duration> {
        let text = fs::read_to_string("/proc/thread-self/schedstat").ok()?;
        let nanos: u64 = text.split_whitespace().next()?.parse().ok()?;
        Some(Duration::from_nanos(nanos))
    }

    pub(super) fn stat() -> Option<Duration> {
        let text = fs::read_to_string("/proc/thread-self/stat").ok()?;
        // The command name in parentheses can hold spaces, so count
        // fields from the closing parenthesis. User and system time are
        // fields 14 and 15 of the line.
        let rest = &text[text.rfind(')')? + 1..];
        let mut fields = rest.split_whitespace().skip(11);
        let user: u64 = fields.next()?.parse().ok()?;
        let system: u64 = fields.next()?.parse().ok()?;
        Some(Duration::from_millis(
            (user + system) * 1000 / TICKS_PER_SECOND,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::thread_cpu_time;

    #[test]
    fn cpu_time_grows_with_work() {
        let Some(before) = thread_cpu_time() else {
            return;
        };
        let mut x = 1.0_f64;
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < 50 {
            x = std::hint::black_box(x.sin() + 1.0);
        }
        let after = thread_cpu_time().expect("cpu time");
        assert!(after > before, "{before:?} then {after:?}");
    }
}
