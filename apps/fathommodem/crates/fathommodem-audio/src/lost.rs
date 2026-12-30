// SPDX-License-Identifier: GPL-2.0-or-later

//! Input samples lost before the modem could read them.

use std::io;

/// Turns a stream's running count of lost samples into one report for each
/// loss.
#[derive(Default)]
pub(crate) struct Lost {
    reported: u64,
}

impl Lost {
    /// Look at the count again.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::Interrupted`] if more were lost since the last
    /// look. The device is still running.
    pub(crate) fn check(&mut self, total: u64) -> io::Result<()> {
        let new = total.saturating_sub(self.reported);
        if new == 0 {
            return Ok(());
        }
        self.reported = total;
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            format!("{new} samples did not fit the buffer and were lost ({total} since the start)"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::Lost;
    use std::io::ErrorKind;

    #[test]
    fn each_loss_is_reported_once_with_the_total() {
        let mut lost = Lost::default();
        assert!(lost.check(0).is_ok());
        let e = lost.check(480).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::Interrupted);
        assert!(lost.check(480).is_ok());
        let e = lost.check(500).unwrap_err().to_string();
        assert!(e.starts_with("20 samples") && e.contains("500"), "{e}");
    }
}
