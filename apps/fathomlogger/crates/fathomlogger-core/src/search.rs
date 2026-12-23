use crate::grid::Grid;
use crate::mode::ModeFamily;
use crate::prefix::wpx_prefix;
use crate::qso::{QslSource, Qso};
use crate::time::UtcDate;
use crate::was::CANADA_DXCC;

/// The filters on where the other station is. The log window answers these
/// from its country file and confirmation reports too.
pub const PLACE_FILTERS: [&str; 10] = [
    "dxcc", "state", "county", "grid", "cqz", "ituz", "cont", "province", "prefix", "iota",
];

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

/// Contact fields to match alongside the ordinary full-text terms. Dates and
/// minutes are stored in UTC, using ADIF digits in both stores.
#[derive(Default, Debug)]
pub struct HistoryQuery {
    pub words: Vec<String>,
    /// A call, where `*` stands for any characters.
    pub call: Option<String>,
    pub station: Option<String>,
    pub operator: Option<String>,
    pub band: Option<String>,
    pub mode: Option<String>,
    /// `mode:phone` and `mode:digital`, which ADIF does not use as modes.
    pub family: Option<ModeFamily>,
    /// `YYYY`, `YYYYMM` or `YYYYMMDD`.
    pub date: Option<String>,
    pub minute: Option<String>,
    /// What only a contact has.
    pub contact: Vec<ContactFilter>,
}

/// A filter on something only a contact records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContactFilter {
    /// The start of a locator. A contact on a grid line has several.
    Grid(String),
    /// Confirmed by any of these, or by none of them.
    Confirmed(Vec<QslSource>, bool),
    /// The entity number the record carries.
    Dxcc(u16),
    State(String),
    CqZone(u8),
    ItuZone(u8),
    /// `NA`, as `CONT` in the record.
    Continent(String),
    /// A Canadian province or territory.
    Province(String),
    /// The prefix of the call, by the CQ WPX rules.
    Prefix(String),
    Iota(String),
    /// `HARTFORD` or `CT,HARTFORD`.
    County(String),
    Park(String),
    MyPark(String),
    Summit(String),
    MySummit(String),
    /// Through a satellite, or not.
    ViaSatellite(bool),
    /// `AO-7`, with `_` for a space.
    Satellite(String),
    /// The radio position it was made at.
    Position(String),
}

impl ContactFilter {
    /// `None` when `key` is not one of these, `Some(None)` when its value is
    /// not usable.
    fn parse(key: &str, value: &str) -> Option<Option<Self>> {
        let text = value.to_string();
        Some(match key {
            "GRID" => {
                // Whatever is missing from a valid start can be filled in.
                let whole = "AA00AA".get(value.len()..).map(|rest| text.clone() + rest);
                whole
                    .filter(|whole| Grid::parse(whole).is_ok())
                    .map(|_| Self::Grid(text))
            }
            "CONFIRMED" => match value {
                "YES" => Some(Self::Confirmed(QslSource::ALL.to_vec(), true)),
                "NO" => Some(Self::Confirmed(QslSource::ALL.to_vec(), false)),
                "CARD" => Some(Self::Confirmed(vec![QslSource::Card], true)),
                "LOTW" => Some(Self::Confirmed(vec![QslSource::Lotw], true)),
                "EQSL" => Some(Self::Confirmed(vec![QslSource::Eqsl], true)),
                _ => None,
            },
            "DXCC" => value.parse().ok().map(Self::Dxcc),
            "STATE" => Some(Self::State(text)),
            "CQZ" => value.parse().ok().map(Self::CqZone),
            "ITUZ" => value.parse().ok().map(Self::ItuZone),
            "CONT" => Some(Self::Continent(text)),
            "PROVINCE" => Some(Self::Province(text)),
            "PREFIX" => Some(Self::Prefix(text)),
            "IOTA" => Some(Self::Iota(text)),
            // A search splits at spaces, so a name has _ in their place.
            "COUNTY" => Some(Self::County(text.replace('_', " "))),
            "PARK" => Some(Self::Park(text)),
            "MYPARK" => Some(Self::MyPark(text)),
            "SUMMIT" => Some(Self::Summit(text)),
            "MYSUMMIT" => Some(Self::MySummit(text)),
            "POSITION" => Some(Self::Position(text)),
            "SAT" => Some(match value {
                "YES" => Self::ViaSatellite(true),
                "NO" => Self::ViaSatellite(false),
                _ => Self::Satellite(text.replace('_', " ")),
            }),
            _ => return None,
        })
    }

    fn matches(&self, qso: &Qso) -> bool {
        let activity = || qso.activity().ok();
        match self {
            Self::Grid(start) => {
                let several = qso.adif_value("VUCC_GRIDS").unwrap_or("");
                several
                    .split(',')
                    .filter_map(|grid| Grid::parse(grid).ok())
                    .chain(qso.grid.clone())
                    .any(|grid| grid.as_str().starts_with(start.as_str()))
            }
            Self::Position(name) => qso
                .adif_value(crate::POSITION_FIELD)
                .is_some_and(|p| p.eq_ignore_ascii_case(name)),
            Self::Confirmed(sources, want) => qso.confirmed_by_any(sources) == *want,
            Self::Dxcc(entity) => qso.dxcc.unwrap_or(0) == *entity && entity_known(qso),
            Self::State(state) => qso.state.as_deref() == Some(state.as_str()),
            Self::CqZone(zone) => qso.cqz == Some(*zone),
            Self::ItuZone(zone) => qso.ituz == Some(*zone),
            Self::Continent(continent) => qso
                .adif_value("CONT")
                .is_some_and(|c| c.eq_ignore_ascii_case(continent)),
            Self::Province(province) => {
                qso.dxcc == Some(CANADA_DXCC) && qso.state.as_deref() == Some(province.as_str())
            }
            Self::Prefix(prefix) => wpx_prefix(qso.call.as_str()).as_ref() == Some(prefix),
            Self::Iota(iota) => qso.iota.as_deref() == Some(iota.as_str()),
            Self::County(county) => qso.adif_value("CNTY").is_some_and(|whole| {
                let parts =
                    |text: &str| -> Vec<String> { text.split(',').map(county_form).collect() };
                let (has, wanted) = (parts(whole), parts(county));
                has == wanted || (has.len() == 2 && has[1..] == wanted[..])
            }),
            Self::Park(park) => activity()
                .and_then(|a| a.pota)
                .is_some_and(|pota| pota.their_parks.iter().any(|p| p.as_str() == park)),
            Self::MyPark(park) => activity()
                .and_then(|a| a.pota)
                .is_some_and(|pota| pota.my_parks.iter().any(|p| p.as_str() == park)),
            Self::Summit(summit) => activity()
                .and_then(|a| a.sota?.their_summit)
                .is_some_and(|s| s.as_str() == summit),
            Self::ViaSatellite(want) => qso.via_satellite() == *want,
            Self::Satellite(name) => qso
                .satellite()
                .is_some_and(|sat| sat.eq_ignore_ascii_case(name)),
            Self::MySummit(summit) => activity()
                .and_then(|a| a.sota?.my_summit)
                .is_some_and(|s| s.as_str() == summit),
        }
    }
}

/// `MA,Middlesex` in one spelling, or none when it names no US state.
pub fn county_key(text: &str) -> Option<String> {
    let (state, name) = text.split_once(',')?;
    let state = state.trim().to_ascii_uppercase();
    let name = county_form(name);
    (crate::is_us_state(&state) && !name.is_empty()).then(|| format!("{state},{name}"))
}

/// A county or state without what logs spell differently: `St. Louis`,
/// `SAINT LOUIS` and `St Louis` are one county.
pub fn county_form(name: &str) -> String {
    let letters = name.chars().filter(char::is_ascii_alphanumeric);
    let form = letters.collect::<String>().to_ascii_uppercase();
    match form.strip_prefix("SAINT") {
        Some(rest) => format!("ST{rest}"),
        None => form,
    }
}

/// `dxcc:0` finds contacts recorded as being in no entity, and not those that
/// leave it out.
fn entity_known(qso: &Qso) -> bool {
    qso.dxcc.is_some() || qso.in_no_entity()
}

impl HistoryQuery {
    /// An unfinished or repeated filter must never widen a bulk operation.
    pub fn parse(input: &str) -> Option<Self> {
        Self::parse_on(input, UtcDate::today())
    }

    /// As [`Self::parse`], with `date:today` meaning `today`.
    pub fn parse_on(input: &str, today: UtcDate) -> Option<Self> {
        let mut q = Self::default();
        let mut keys = Vec::new();
        for word in input.to_ascii_uppercase().split_whitespace() {
            let (key, value) = word.split_once(':').unwrap_or(("", word));
            let filter = match key {
                "CALL" => {
                    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '/' | '*');
                    if !value.chars().all(plain) {
                        return None;
                    }
                    q.call = Some(value.into());
                    None
                }
                "STATION" => {
                    q.station = Some(value.into());
                    None
                }
                "OPERATOR" => {
                    q.operator = Some(value.into());
                    None
                }
                "BAND" => {
                    q.band = Some(value.into());
                    None
                }
                "MODE" => {
                    match value {
                        "PHONE" => q.family = Some(ModeFamily::Phone),
                        "DIGITAL" => q.family = Some(ModeFamily::Digital),
                        _ => q.mode = Some(value.into()),
                    }
                    None
                }
                "DATE" => {
                    q.date = Some(date(value, today)?);
                    None
                }
                "UTC" => {
                    let digits = value.replace(':', "");
                    if digits.len() != 4 {
                        return None;
                    }
                    q.minute = Some(crate::UtcTime::parse_adif(&digits).ok()?.to_cabrillo());
                    None
                }
                _ => match ContactFilter::parse(key, value) {
                    Some(filter) => Some(filter?),
                    None => {
                        q.words.extend(search_tokens(word));
                        continue;
                    }
                },
            };
            q.contact.extend(filter);
            if value.is_empty() || keys.contains(&key.to_string()) {
                return None;
            }
            keys.push(key.to_string());
        }
        Some(q)
    }

    /// Whether `qso` passes every filter. The words are matched by the store.
    pub fn matches(&self, qso: &Qso) -> bool {
        let matches = |want: &Option<String>, actual: Option<&str>| {
            want.as_deref().is_none_or(|v| Some(v) == actual)
        };
        self.call
            .as_deref()
            .is_none_or(|call| like(call, qso.call.as_str()))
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
                .family
                .is_none_or(|v| qso.mode.as_ref().map(crate::Mode::family) == Some(v))
            && self
                .date
                .as_ref()
                .is_none_or(|v| qso.qso_date.to_adif().starts_with(v.as_str()))
            && self
                .minute
                .as_ref()
                .is_none_or(|v| *v == qso.time_on.to_cabrillo())
            && self.contact.iter().all(|filter| filter.matches(qso))
    }
}

/// `today`, or the digits of a year, month or day that exists.
fn date(value: &str, today: UtcDate) -> Option<String> {
    if value == "TODAY" {
        return Some(today.to_adif());
    }
    let digits = value.replace('-', "");
    let first = "00000101".get(digits.len()..)?;
    let whole = matches!(digits.len(), 4 | 6 | 8);
    UtcDate::parse_adif(&format!("{digits}{first}"))
        .ok()
        .filter(|_| whole)
        .map(|_| digits)
}

/// Whether `text` is `pattern`, where `*` stands for any characters.
fn like(pattern: &str, text: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == text,
        Some((start, rest)) => text.strip_prefix(start).is_some_and(|tail| {
            tail.char_indices()
                .map(|(at, _)| at)
                .chain([tail.len()])
                .any(|at| like(rest, &tail[at..]))
        }),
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

    fn found(query: &str) -> bool {
        let field = crate::AdifField::new;
        let qso = Qso::from_fields(&[
            field("CALL", "KH6/N0CALL"),
            field("QSO_DATE", "20261217"),
            field("TIME_ON", "194459"),
            field("BAND", "20m"),
            field("MODE", "SSB"),
            field("GRIDSQUARE", "FN31PR"),
            field("VUCC_GRIDS", "FN31,FN32"),
            field("DXCC", "291"),
            field("STATE", "CT"),
            field("CNTY", "CT,New Haven"),
            field("POTA_REF", "US-9998"),
            field("MY_SOTA_REF", "W1/HA-999"),
            field("LOTW_QSL_RCVD", "Y"),
            field("PROP_MODE", "SAT"),
            field("SAT_NAME", "Test Sat"),
        ])
        .unwrap();
        let today = UtcDate::new(2026, 12, 17).unwrap();
        HistoryQuery::parse_on(query, today).is_some_and(|q| q.matches(&qso))
    }

    #[test]
    fn each_filter_finds_its_contact_and_no_other() {
        for (yes, no) in [
            ("call:kh6/n0call", "call:n0call"),
            ("call:*n0call", "call:n0call*"),
            ("call:kh6*", "call:kh7*"),
            ("call:k*0*l", "call:k*0*x"),
            ("call:*", "call:**1"),
            ("mode:phone", "mode:digital"),
            ("mode:ssb", "mode:cw"),
            ("grid:f", "grid:g"),
            ("grid:fn32", "grid:fn33"),
            ("grid:fn31pr", "grid:fn31pq"),
            ("dxcc:291", "dxcc:0"),
            ("state:ct", "state:ma"),
            ("county:new_haven", "county:haven"),
            ("county:ct,new_haven", "county:ma,new_haven"),
            ("county:CT,_NEW_HAVEN", "county:ct"),
            ("park:us-9998", "mypark:us-9998"),
            ("mysummit:w1/ha-999", "summit:w1/ha-999"),
            ("sat:yes", "sat:no"),
            ("sat:test_sat", "sat:test"),
            ("confirmed:yes", "confirmed:no"),
            ("confirmed:lotw", "confirmed:card"),
            ("date:today", "date:2026-12-16"),
            ("date:2026-12", "date:2026-11"),
            ("date:2026", "date:2025"),
            ("grid:fn31 state:ct date:today", "grid:fn31 state:ma"),
        ] {
            assert!(found(yes), "{yes}");
            assert!(!found(no), "{no}");
        }
    }

    #[test]
    fn an_unfinished_filter_finds_nothing() {
        for bad in [
            "grid:",
            "grid:zz",
            "grid:fn31prx",
            "grid:3",
            "park:",
            "sat:",
            "state:",
            "confirmed:",
            "confirmed:maybe",
            "dxcc:usa",
            "date:20",
            "date:202613",
            "date:2026-12-1",
            "call:[k]*",
            "state:ct state:ct",
            "mode:ssb mode:phone",
            "park:us-9998 park:us-9998",
        ] {
            assert!(HistoryQuery::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn no_entity_is_not_the_same_as_none_recorded() {
        let mut fields = vec![
            crate::AdifField::new("CALL", "N0CALL/MM"),
            crate::AdifField::new("QSO_DATE", "20261217"),
            crate::AdifField::new("TIME_ON", "1944"),
        ];
        let q = HistoryQuery::parse("dxcc:0").unwrap();
        assert!(!q.matches(&Qso::from_fields(&fields).unwrap()));
        fields.push(crate::AdifField::new("DXCC", "0"));
        assert!(q.matches(&Qso::from_fields(&fields).unwrap()));
    }
}
