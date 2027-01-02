//! Help while a call is typed: matches from a check-partial list, the calls
//! one character away, and what the station sent last time. Nothing here
//! changes the entry line; the window shows these and the operator chooses.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;

use crate::qso::Qso;

fn normalize(raw: &str) -> String {
    fathom_callsign::normalize(raw)
}

/// Calls from a Super Check Partial `MASTER.SCP` file, read by the same rules
/// as FathomCW's: lines starting with `!` or `#` are comments, blank lines
/// are skipped, and each other line is one call. Calls from the log can be
/// added, so a station worked before matches even when the file lacks it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckPartial {
    calls: BTreeSet<String>,
}

impl CheckPartial {
    pub fn parse(text: &str) -> Self {
        Self::from_calls(
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('#')),
        )
    }

    pub fn from_calls<'a>(calls: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            calls: calls
                .into_iter()
                .map(normalize)
                .filter(|c| !c.is_empty())
                .collect(),
        }
    }

    /// Both lists in one.
    pub fn union(&self, other: &Self) -> Self {
        Self {
            calls: self.calls.union(&other.calls).cloned().collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.calls.len()
    }

    pub fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }

    pub fn contains(&self, call: &str) -> bool {
        self.calls.contains(&normalize(call))
    }

    /// Calls containing `partial`, at most `limit`, the exact call first and
    /// then in order. Fewer than two characters match nothing.
    pub fn matches(&self, partial: &str, limit: usize) -> Vec<String> {
        let partial = normalize(partial);
        if partial.len() < 2 {
            return Vec::new();
        }
        let exact = self.calls.get(&partial).cloned();
        exact
            .iter()
            .cloned()
            .chain(
                self.calls
                    .iter()
                    .filter(|c| **c != partial && c.contains(&partial))
                    .cloned(),
            )
            .take(limit)
            .collect()
    }

    /// Calls one character away from `call` (one changed, added or
    /// dropped), at most `limit`, in order. The call itself is not one.
    pub fn neighbours(&self, call: &str, limit: usize) -> Vec<String> {
        let call = normalize(call);
        if call.len() < 3 {
            return Vec::new();
        }
        self.calls
            .iter()
            .filter(|c| one_apart(&call, c))
            .take(limit)
            .cloned()
            .collect()
    }
}

/// Exactly one character changed, added or dropped.
pub fn one_apart(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    match long.len() - short.len() {
        0 => short.iter().zip(long).filter(|(x, y)| x != y).count() == 1,
        1 => {
            let first = short
                .iter()
                .zip(long)
                .position(|(x, y)| x != y)
                .unwrap_or(short.len());
            short[first..] == long[first + 1..]
        }
        _ => false,
    }
}

/// What a station sent before, offered as a suggestion.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryHint {
    pub call: String,
    pub name: Option<String>,
    pub state: Option<String>,
    pub grid: Option<String>,
    pub zone: Option<u8>,
    /// The received exchange, when it was not a serial number.
    pub exchange: Option<String>,
}

impl HistoryHint {
    fn fill_from(&mut self, other: &HistoryHint) {
        let keep = |mine: &mut Option<String>, theirs: &Option<String>| {
            if mine.is_none() {
                mine.clone_from(theirs);
            }
        };
        keep(&mut self.name, &other.name);
        keep(&mut self.state, &other.state);
        keep(&mut self.grid, &other.grid);
        keep(&mut self.exchange, &other.exchange);
        if self.zone.is_none() {
            self.zone = other.zone;
        }
    }
}

/// What each call sent last, from the log or a call history file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallHistory {
    by_call: HashMap<String, HistoryHint>,
}

impl CallHistory {
    /// The latest value of each field for each call. A received exchange of
    /// digits only is a serial number and is not offered again.
    pub fn from_log(qsos: &[Qso]) -> Self {
        let mut order: Vec<&Qso> = qsos.iter().collect();
        order.sort_by_key(|q| std::cmp::Reverse((q.qso_date, q.time_on)));
        let mut history = Self::default();
        for q in order {
            let text = |v: &Option<String>| {
                v.as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            let older = HistoryHint {
                call: q.call.as_str().to_string(),
                name: text(&q.name),
                state: text(&q.state),
                grid: q.grid.as_ref().map(|g| g.as_str().to_string()),
                zone: q.cqz,
                exchange: text(&q.srx).filter(|s| !s.chars().all(|c| c.is_ascii_digit())),
            };
            history
                .by_call
                .entry(older.call.clone())
                .or_insert_with(|| HistoryHint {
                    call: older.call.clone(),
                    ..HistoryHint::default()
                })
                .fill_from(&older);
        }
        history
    }

    /// A call history file: a `!!Order!!,Call,Name,...` line names the
    /// columns of the comma-separated lines after it. `Call`, `Name`,
    /// `State`, `CqZone`, `Grid` (or `Loc1`) and `Exch1` are read; other
    /// columns are skipped. Lines starting with `#` are comments.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut columns: Option<Vec<String>> = None;
        let mut history = Self::default();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let cells: Vec<&str> = line.split(',').map(str::trim).collect();
            if cells[0].eq_ignore_ascii_case("!!Order!!") {
                columns = Some(cells[1..].iter().map(|c| c.to_ascii_uppercase()).collect());
                continue;
            }
            let Some(columns) = columns.as_ref() else {
                return Err(
                    "a call history file starts with a !!Order!! line naming its columns".into(),
                );
            };
            let cell = |name: &str| {
                columns
                    .iter()
                    .position(|c| c == name)
                    .and_then(|i| cells.get(i))
                    .filter(|v| !v.is_empty())
                    .map(|v| v.to_string())
            };
            let Some(call) = cell("CALL").map(|c| normalize(&c)) else {
                continue;
            };
            let hint = HistoryHint {
                call: call.clone(),
                name: cell("NAME"),
                state: cell("STATE").map(|s| s.to_ascii_uppercase()),
                grid: cell("GRID")
                    .or_else(|| cell("LOC1"))
                    .map(|g| g.to_ascii_uppercase()),
                zone: cell("CQZONE").and_then(|z| z.parse().ok()),
                exchange: cell("EXCH1"),
            };
            history.by_call.insert(call, hint);
        }
        if columns.is_none() {
            return Err(
                "a call history file starts with a !!Order!! line naming its columns".into(),
            );
        }
        Ok(history)
    }

    /// What `call` sent, with the log's values ahead of the file's.
    pub fn hint(&self, call: &str, fallback: Option<&CallHistory>) -> Option<HistoryHint> {
        let call = normalize(call);
        let mine = self.by_call.get(&call);
        let theirs = fallback.and_then(|f| f.by_call.get(&call));
        match (mine, theirs) {
            (Some(m), Some(t)) => {
                let mut hint = m.clone();
                hint.fill_from(t);
                Some(hint)
            }
            (Some(h), None) | (None, Some(h)) => Some(h.clone()),
            (None, None) => None,
        }
    }

    pub fn len(&self) -> usize {
        self.by_call.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_call.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adif_field::AdifField;

    const SCP: &str = "! example list\n# fictional calls\nK1ABC\nk1abd\n\nK1AMXT\nW1AMXY\nN0CALL\n";

    #[test]
    fn three_letters_show_the_matching_calls() {
        let scp = CheckPartial::parse(SCP);
        assert_eq!(scp.len(), 5);
        assert!(scp.contains("k1abd"));
        assert_eq!(scp.matches("1AB", 10), ["K1ABC", "K1ABD"]);
        assert_eq!(scp.matches("k1abc", 10), ["K1ABC"]);
        assert_eq!(scp.matches("AM", 1), ["K1AMXT"]);
        assert!(scp.matches("K", 10).is_empty());
    }

    #[test]
    fn a_busted_call_shows_its_neighbours() {
        let scp = CheckPartial::parse(SCP);
        // One changed, one dropped, one added.
        assert_eq!(scp.neighbours("K1ABX", 10), ["K1ABC", "K1ABD"]);
        assert_eq!(scp.neighbours("K1AMT", 10), ["K1AMXT"]);
        assert_eq!(scp.neighbours("W1AMXYZ", 10), ["W1AMXY"]);
        assert!(scp.neighbours("K1ABC", 10).iter().all(|c| c != "K1ABC"));
        assert!(scp.neighbours("N0CALL", 10).is_empty());
        let both = scp.union(&CheckPartial::from_calls(["k1abe"]));
        assert_eq!(both.neighbours("K1ABC", 10), ["K1ABD", "K1ABE"]);
    }

    fn logged(call: &str, date: &str, extra: &[(&str, &str)]) -> Qso {
        let mut fields = vec![
            AdifField::new("CALL", call),
            AdifField::new("QSO_DATE", date),
            AdifField::new("TIME_ON", "194400"),
            AdifField::new("BAND", "20M"),
            AdifField::new("MODE", "CW"),
        ];
        fields.extend(extra.iter().map(|(n, v)| AdifField::new(*n, *v)));
        Qso::from_fields(&fields).unwrap()
    }

    #[test]
    fn the_log_remembers_the_latest_exchange_but_not_serials() {
        let log = [
            logged(
                "K1ABC",
                "20261101",
                &[("NAME", "Avery"), ("STATE", "MA"), ("SRX", "1D EMA")],
            ),
            logged("K1ABC", "20261217", &[("STATE", "NH"), ("SRX", "042")]),
        ];
        let history = CallHistory::from_log(&log);
        let hint = history.hint("k1abc", None).unwrap();
        assert_eq!(hint.state.as_deref(), Some("NH"), "the latest state");
        assert_eq!(hint.name.as_deref(), Some("Avery"), "kept from before");
        assert_eq!(
            hint.exchange.as_deref(),
            Some("1D EMA"),
            "the serial is skipped"
        );
        assert_eq!(history.hint("W1AMXY", None), None);
    }

    #[test]
    fn a_call_history_file_fills_what_the_log_lacks() {
        let file = CallHistory::parse(
            "# fictional\n!!Order!!,Call,Name,State,CqZone,Exch1\nK1ABC,Robin,MA,5,1D\nW1AMXY,Sam,CT,5,\n",
        )
        .unwrap();
        assert_eq!(file.len(), 2);
        let log = CallHistory::from_log(&[logged("K1ABC", "20261217", &[("STATE", "NH")])]);
        let hint = log.hint("K1ABC", Some(&file)).unwrap();
        assert_eq!(
            (
                hint.state.as_deref(),
                hint.name.as_deref(),
                hint.zone,
                hint.exchange.as_deref()
            ),
            (Some("NH"), Some("Robin"), Some(5), Some("1D"))
        );
        assert_eq!(log.hint("W1AMXY", Some(&file)).unwrap().exchange, None);
        assert!(CallHistory::parse("K1ABC,Robin\n").is_err());
    }
}
