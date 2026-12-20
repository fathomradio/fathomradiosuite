/// Tokens of a logbook search. Letters, digits, `-`, and `/` stay together;
/// everything else separates tokens. The memory store and the FTS5 query builder
/// both start from this split.
pub fn search_tokens(query: &str) -> Vec<String> {
    query
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '/'))
        .filter(|token| !token.is_empty())
        .map(|token| token.to_ascii_uppercase())
        .collect()
}

/// Exact contact fields alongside the ordinary full-text terms. Dates and
/// minutes are stored in UTC, using ADIF digits in both stores.
#[derive(Default, Debug)]
pub struct HistoryQuery {
    pub words: Vec<String>,
    pub call: Option<String>,
    pub station: Option<String>,
    pub operator: Option<String>,
    pub band: Option<String>,
    pub mode: Option<String>,
    pub date: Option<String>,
    pub minute: Option<String>,
}

impl HistoryQuery {
    /// An unfinished or repeated filter must never widen a bulk operation.
    pub fn parse(input: &str) -> Option<Self> {
        let mut q = Self::default();
        for word in input.to_ascii_uppercase().split_whitespace() {
            let (key, value) = word.split_once(':').unwrap_or(("", word));
            let (field, value) = match key {
                "CALL" => (&mut q.call, value.to_string()),
                "STATION" => (&mut q.station, value.to_string()),
                "OPERATOR" => (&mut q.operator, value.to_string()),
                "BAND" => (&mut q.band, value.to_string()),
                "MODE" => (&mut q.mode, value.to_string()),
                "DATE" => (
                    &mut q.date,
                    crate::UtcDate::parse_adif(&value.replace('-', ""))
                        .ok()?
                        .to_adif(),
                ),
                "UTC" => {
                    let digits = value.replace(':', "");
                    if digits.len() != 4 {
                        return None;
                    }
                    (
                        &mut q.minute,
                        crate::UtcTime::parse_adif(&digits).ok()?.to_cabrillo(),
                    )
                }
                _ => {
                    q.words.extend(search_tokens(word));
                    continue;
                }
            };
            if value.is_empty() || field.replace(value).is_some() {
                return None;
            }
        }
        Some(q)
    }

    pub(crate) fn matches(&self, qso: &crate::Qso) -> bool {
        let matches = |want: &Option<String>, actual: Option<&str>| {
            want.as_deref().is_none_or(|v| Some(v) == actual)
        };
        matches(&self.call, Some(qso.call.as_str()))
            && matches(
                &self.station,
                qso.station_call.as_ref().map(crate::Callsign::as_str),
            )
            && matches(
                &self.operator,
                qso.operator.as_ref().map(crate::Callsign::as_str),
            )
            && matches(&self.band, qso.band.map(|b| b.as_adif()))
            && matches(&self.mode, qso.mode.as_ref().map(crate::Mode::as_adif))
            && self
                .date
                .as_ref()
                .is_none_or(|v| *v == qso.qso_date.to_adif())
            && self
                .minute
                .as_ref()
                .is_none_or(|v| *v == qso.time_on.to_cabrillo())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_park_and_a_word() {
        assert_eq!(
            search_tokens("  ridge  US-9998 "),
            vec!["RIDGE".to_string(), "US-9998".to_string()]
        );
    }
}
