// SPDX-License-Identifier: GPL-2.0-or-later

//! A Markdown report of a run.

use std::fmt::Write;

/// One scenario's result.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// Scenario name.
    pub name: String,
    /// Passed, failed, or skipped with a reason.
    pub status: Status,
    /// What was measured or seen.
    pub notes: Vec<String>,
}

/// How a scenario ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// The check held.
    Passed,
    /// The check did not hold.
    Failed,
    /// Not run, with why.
    Skipped(String),
}

/// A whole run.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// `name = value` lines for the header: revisions, OS, versions.
    pub context: Vec<(String, String)>,
    /// Results in run order.
    pub outcomes: Vec<Outcome>,
}

impl Report {
    /// Add a result from a scenario.
    pub fn record(&mut self, name: &str, result: Result<Vec<String>, String>) {
        let (status, notes) = match result {
            Ok(notes) => (Status::Passed, notes),
            Err(why) => (Status::Failed, vec![why]),
        };
        self.outcomes.push(Outcome {
            name: name.into(),
            status,
            notes,
        });
    }

    /// Add a scenario that was not run.
    pub fn skip(&mut self, name: &str, why: &str) {
        self.outcomes.push(Outcome {
            name: name.into(),
            status: Status::Skipped(why.into()),
            notes: Vec::new(),
        });
    }

    /// Whether any scenario failed.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.outcomes.iter().any(|o| o.status == Status::Failed)
    }

    /// The report as Markdown.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut out = String::from("# Suite check\n\n");
        for (name, value) in &self.context {
            let _ = writeln!(out, "- {name}: {value}");
        }
        out.push_str("\n| Scenario | Result | Evidence |\n| --- | --- | --- |\n");
        for outcome in &self.outcomes {
            let result = match &outcome.status {
                Status::Passed => "passed".to_string(),
                Status::Failed => "**failed**".to_string(),
                Status::Skipped(why) => format!("skipped: {why}"),
            };
            let notes = outcome
                .notes
                .iter()
                .map(|n| n.replace('|', "\\|").replace('\n', " "))
                .collect::<Vec<_>>()
                .join("; ");
            let _ = writeln!(out, "| {} | {result} | {notes} |", outcome.name);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_shows_each_result() {
        let mut report = Report::default();
        report.context.push(("fathom".into(), "abc".into()));
        report.record("one", Ok(vec!["a | b".into()]));
        report.record("two", Err("broke".into()));
        report.skip("three", "no binary");
        let text = report.markdown();
        assert!(text.contains("- fathom: abc"));
        assert!(text.contains("| one | passed | a \\| b |"));
        assert!(text.contains("| two | **failed** | broke |"));
        assert!(text.contains("| three | skipped: no binary |  |"));
        assert!(report.failed());
    }
}
