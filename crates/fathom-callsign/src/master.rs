// SPDX-License-Identifier: GPL-2.0-or-later

//! A Super Check Partial master list.
//!
//! Lines starting with `!` or `#` are comments. Blank lines are skipped.
//! Each remaining line is one callsign. The operator supplies the file.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use crate::normalize;

/// Calls loaded from a `Master.scp` file.
#[derive(Clone, Debug, Default)]
pub struct MasterScp {
    calls: HashSet<String>,
}

impl MasterScp {
    /// Parse `text`.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let calls = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('!') && !line.starts_with('#'))
            .map(normalize)
            .filter(|call| !call.is_empty())
            .collect();
        Self { calls }
    }

    /// Read a file the operator saved.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the file cannot be read.
    pub fn load(path: &Path) -> io::Result<Self> {
        Ok(Self::parse(&fs::read_to_string(path)?))
    }

    /// Whether `call` is in the list. Matching is case-insensitive.
    #[must_use]
    pub fn contains(&self, call: &str) -> bool {
        self.calls.contains(&normalize(call))
    }

    /// How many calls were loaded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.calls.len()
    }

    /// Whether [`len`](Self::len) is zero.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_skipped_and_lookup_is_case_insensitive() {
        let text = "\
! not a current master\n\
# another comment\n\
\n\
W1AMXY\n\
k1amxt\n";
        let master = MasterScp::parse(text);
        assert_eq!(master.len(), 2);
        assert!(master.contains("w1amxy"));
        assert!(master.contains("K1AMXT"));
        assert!(!master.contains("N0CALL"));
    }
}
