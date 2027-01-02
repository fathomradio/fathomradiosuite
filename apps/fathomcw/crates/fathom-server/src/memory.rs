//! The listener's own memory use, for the health report.

/// Resident memory now and its peak since start, in bytes. Linux only;
/// `None` elsewhere.
#[must_use]
pub fn resident() -> Option<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        parse_status(&status)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// `VmRSS` and `VmHWM` from a `/proc/<pid>/status` file, in bytes.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_status(status: &str) -> Option<(u64, u64)> {
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|kb| kb.parse::<u64>().ok())
            .map(|kb| kb * 1024)
    };
    Some((field("VmRSS:")?, field("VmHWM:")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_resident_and_peak_from_proc_status() {
        let status =
            "Name:\tfathom\nVmPeak:\t  900000 kB\nVmHWM:\t   51500 kB\nVmRSS:\t   39800 kB\n";
        assert_eq!(parse_status(status), Some((39_800 * 1024, 51_500 * 1024)));
        assert_eq!(parse_status("Name:\tfathom\n"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_process_has_resident_memory() {
        let (rss, peak) = resident().expect("proc status");
        assert!(rss > 0 && peak >= rss);
    }
}
