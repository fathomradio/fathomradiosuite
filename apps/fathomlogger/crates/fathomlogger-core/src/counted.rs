//! Which contacts count toward awards, scores and needed spots.

use serde::Deserialize;

use crate::{DomainError, PlaceFrom, Qso, UtcDate, UtcTime};

/// What a contact must have to count. An empty text asks for nothing. The
/// log itself is never changed by this.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Counted {
    /// The call the contact was made with.
    pub station: String,
    /// The start of the operator's own grid.
    pub grid: String,
    /// The first UTC minute that counts, `2026-01-31 13:00`, or a day.
    pub since: String,
    /// Whose word decides where a station was.
    pub place: PlaceFrom,
}

/// Why a contact does not count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Excluded {
    Station,
    NoStation,
    Grid,
    NoGrid,
    Before,
}

impl Excluded {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Station => "another station call",
            Self::NoStation => "no station call in the record",
            Self::Grid => "another grid",
            Self::NoGrid => "no grid of yours in the record",
            Self::Before => "before the start",
        }
    }
}

/// A [`Counted`] that can be used.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CountedRule {
    station: Option<String>,
    grid: Option<String>,
    since: Option<(UtcDate, UtcTime)>,
    pub place: PlaceFrom,
}

impl Counted {
    /// # Errors
    ///
    /// The grid or the time cannot be read.
    pub fn rule(&self) -> Result<CountedRule, DomainError> {
        let text = |raw: &str| {
            let raw = raw.trim().to_ascii_uppercase();
            (!raw.is_empty()).then_some(raw)
        };
        let grid = text(&self.grid);
        if let Some(grid) = &grid {
            // Whatever is missing from a valid start can be filled in.
            let whole = "AA00AA".get(grid.len()..).map(|rest| grid.clone() + rest);
            whole
                .and_then(|whole| crate::Grid::parse(&whole).ok())
                .ok_or_else(|| DomainError::Grid(self.grid.trim().into()))?;
        }
        let since = text(&self.since).map(|raw| {
            let (day, time) = raw.split_once([' ', 'T']).unwrap_or((&raw, "0000"));
            Ok::<_, DomainError>((
                UtcDate::parse_adif(&day.replace('-', ""))?,
                UtcTime::parse_adif(&time.replace(':', ""))?,
            ))
        });
        Ok(CountedRule {
            station: text(&self.station),
            grid,
            since: since.transpose()?,
            place: self.place,
        })
    }
}

impl CountedRule {
    /// Why `qso` does not count, or `None` when it does.
    pub fn excludes(&self, qso: &Qso) -> Option<Excluded> {
        if let Some(wanted) = &self.station {
            match &qso.station_call {
                None => return Some(Excluded::NoStation),
                Some(call) if call.as_str() != wanted => return Some(Excluded::Station),
                Some(_) => {}
            }
        }
        if let Some(wanted) = &self.grid {
            match own_grid(qso) {
                None => return Some(Excluded::NoGrid),
                Some(grid) if !grid.starts_with(wanted) => return Some(Excluded::Grid),
                Some(_) => {}
            }
        }
        let early = |since| (qso.qso_date, qso.time_on) < since;
        self.since.is_some_and(early).then_some(Excluded::Before)
    }
}

/// The operator's own grid in the record, in capitals.
pub fn own_grid(qso: &Qso) -> Option<String> {
    let grid = qso.adif_value("MY_GRIDSQUARE")?.trim().to_ascii_uppercase();
    (!grid.is_empty()).then_some(grid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Callsign;

    #[test]
    fn a_contact_counts_by_station_grid_and_start() {
        let mut qso = Qso::new(
            Callsign::parse("K1ABC").unwrap(),
            UtcDate::parse_adif("20260131").unwrap(),
            UtcTime::parse_adif("1300").unwrap(),
        );
        let why = |station: &str, grid: &str, since: &str, qso: &Qso| {
            let counted = Counted {
                station: station.into(),
                grid: grid.into(),
                since: since.into(),
                ..Counted::default()
            };
            counted.rule().unwrap().excludes(qso)
        };
        assert_eq!(why("", " ", "", &qso), None);
        assert_eq!(why("N0CALL", "", "", &qso), Some(Excluded::NoStation));
        assert_eq!(why("", "FN31", "", &qso), Some(Excluded::NoGrid));
        qso.station_call = Callsign::parse("N0CALL").ok();
        qso.set_adif_value("MY_GRIDSQUARE", Some("fn31ab"));
        assert_eq!(why("n0call", "fn31", "2026-01-31 13:00", &qso), None);
        assert_eq!(why("K1ABD", "", "", &qso), Some(Excluded::Station));
        assert_eq!(why("", "FN42", "", &qso), Some(Excluded::Grid));
        assert_eq!(
            why("", "", "2026-01-31T13:01", &qso),
            Some(Excluded::Before)
        );
        assert_eq!(why("", "", "2026-01-31", &qso), None);
        assert_eq!(why("", "", "2026-02-01", &qso), Some(Excluded::Before));
        for (grid, since) in [("ZZ99", ""), ("FN31ABCD", ""), ("", "soon")] {
            let counted = Counted {
                grid: grid.into(),
                since: since.into(),
                ..Counted::default()
            };
            assert!(counted.rule().is_err(), "{grid}{since}");
        }
    }
}
