// SPDX-License-Identifier: GPL-2.0-or-later

//! What an app says about its own records: contacts that wait to be sent,
//! and backups (station API 1.16). The station panel shows it.

use serde::{Deserialize, Serialize};

/// One thing an app looks after, such as its uploads or its backup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthItem {
    /// `uploads`, `shared_log`, `backup` or another short word.
    pub kind: String,
    /// How many contacts wait.
    #[serde(default)]
    pub waiting: u32,
    /// How many wait for the operator to decide.
    #[serde(default)]
    pub review: u32,
    /// UTC milliseconds since 1970 when it last worked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ok_ms: Option<i64>,
    /// What is wrong, in a short line for the operator. Empty when nothing is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
}

impl HealthItem {
    /// Most items an app may report.
    pub const MOST: usize = 8;
    /// Longest `problem`, in characters.
    pub const MAX_TEXT: usize = 200;

    /// Why a report should not be sent, if anything.
    #[must_use]
    pub fn problem_with(items: &[Self]) -> Option<&'static str> {
        if items.len() > Self::MOST {
            return Some("at most 8 health items");
        }
        for (n, item) in items.iter().enumerate() {
            let word = !item.kind.is_empty()
                && item.kind.len() <= 32
                && item
                    .kind
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !word {
                return Some("a health item's kind is a short lowercase word");
            }
            if items[..n].iter().any(|other| other.kind == item.kind) {
                return Some("a health item appears twice");
            }
            if item.problem.chars().count() > Self::MAX_TEXT
                || item.problem.chars().any(char::is_control)
            {
                return Some("a health item's problem is one line of at most 200 characters");
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: &str, problem: &str) -> HealthItem {
        HealthItem {
            kind: kind.into(),
            problem: problem.into(),
            ..HealthItem::default()
        }
    }

    #[test]
    fn a_report_is_short_and_plain() {
        assert_eq!(HealthItem::problem_with(&[]), None);
        let good = [item("uploads", ""), item("backup", "the drive is full")];
        assert_eq!(HealthItem::problem_with(&good), None);
        for bad in [
            vec![item("", "")],
            vec![item("Two words", "")],
            vec![item("backup", ""), item("backup", "")],
            vec![item("backup", "two\nlines")],
            vec![item("backup", &"x".repeat(201))],
            (0..9).map(|n| item(&format!("k{n}"), "")).collect(),
        ] {
            assert!(HealthItem::problem_with(&bad).is_some(), "{bad:?}");
        }
    }
}
