//! Reading a Cabrillo 3.0 log back into contacts.
//!
//! A `QSO:` line is `freq mode date time`, then the entrant's call and sent
//! exchange, then the other station's call and received exchange, and an
//! optional transmitter number. The split between the two halves is not in
//! the file, so it is taken from the symmetry of the line: the sent and
//! received exchanges have the same number of fields. A report at the start
//! of an exchange (`599`, `59`) becomes `RST_SENT` or `RST_RCVD`; the rest is
//! `STX` or `SRX`. `X-QSO:` lines were excluded by the entrant and are
//! skipped.

use fathomlogger_core::{AdifField, Band, Qso, TRANSMITTER_FIELD};

/// What a Cabrillo file gave.
#[derive(Clone, Debug, PartialEq)]
pub struct CabrilloImport {
    /// `CONTEST:`, written to each contact as `CONTEST_ID`.
    pub contest: Option<String>,
    /// `CALLSIGN:`.
    pub callsign: Option<String>,
    pub qsos: Vec<Qso>,
    /// `X-QSO:` lines left out.
    pub excluded: usize,
}

/// `PH` and `RY` name a mode family; `DG` names none, so `digital` says
/// which ADIF mode those lines were. Without it a `DG` line is refused.
fn mode_for(code: &str, digital: Option<&str>) -> Result<String, String> {
    Ok(match code.to_ascii_uppercase().as_str() {
        "CW" => "CW".into(),
        "PH" => "SSB".into(),
        "FM" => "FM".into(),
        "RY" => "RTTY".into(),
        "DG" => match digital.map(str::trim).filter(|m| !m.is_empty()) {
            Some(mode) => mode.to_ascii_uppercase(),
            None => {
                return Err("DG does not say which digital mode; choose one for DG lines".into())
            }
        },
        other => return Err(format!("unknown mode {other}")),
    })
}

/// A Cabrillo frequency: kilohertz up to 30 MHz, or a name such as `144` or
/// `1.2G` for the bands above. A frequency at the bottom
/// edge of its band is what writers put when they only knew the band, so it
/// gives the band alone.
fn frequency(raw: &str) -> Result<(Band, Option<u64>), String> {
    let named = |band: &Band| {
        band.cabrillo_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(raw))
    };
    if let Some(band) = Band::ALL.into_iter().find(named) {
        return Ok((band, None));
    }
    let number: u64 = raw
        .parse()
        .map_err(|_| format!("{raw} is not a frequency this logbook keeps"))?;
    if number < 1_800 {
        let band = Band::from_hz(number * 1_000_000)
            .ok_or_else(|| format!("{raw} MHz is not a band this logbook keeps"))?;
        return Ok((band, None));
    }
    let hz = number * 1_000;
    let band =
        Band::from_hz(hz).ok_or_else(|| format!("{raw} kHz is outside the amateur bands"))?;
    Ok((band, (band.cabrillo_khz() != number).then_some(hz)))
}

fn is_report(token: &str) -> bool {
    let b = token.as_bytes();
    matches!(b.len(), 2 | 3)
        && (b'1'..=b'5').contains(&b[0])
        && b[1..].iter().all(|c| (b'1'..=b'9').contains(c))
}

/// Report and exchange from one half of a line.
fn exchange(tokens: &[&str]) -> (Option<String>, Option<String>) {
    let (report, rest) = match tokens.split_first() {
        Some((first, rest)) if is_report(first) => (Some(first.to_string()), rest),
        _ => (None, tokens),
    };
    let rest = rest.join(" ");
    (report, (!rest.is_empty() && rest != "-").then_some(rest))
}

fn qso_line(rest: &str, contest: Option<&str>, digital: Option<&str>) -> Result<Qso, String> {
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.len() < 6 {
        return Err("too few fields".into());
    }
    let (band, hz) = frequency(tokens[0])?;
    let mode = mode_for(tokens[1], digital)?;
    let date = tokens[2].replace('-', "");
    let time = tokens[3];
    let mut halves = &tokens[4..];
    let mut transmitter = None;
    if halves.len() % 2 == 1 {
        // The last field is the transmitter number.
        transmitter = halves.last().filter(|t| ["0", "1"].contains(t));
        halves = &halves[..halves.len() - 1];
    }
    let half = halves.len() / 2;
    let (mine, theirs) = halves.split_at(half);
    let (rst_sent, stx) = exchange(&mine[1..]);
    let (rst_rcvd, srx) = exchange(&theirs[1..]);

    let mut fields = vec![
        AdifField::new("CALL", theirs[0]),
        AdifField::new("QSO_DATE", date),
        AdifField::new("TIME_ON", time),
        AdifField::new("BAND", band.as_adif()),
        AdifField::new("MODE", mode),
        AdifField::new("STATION_CALLSIGN", mine[0]),
    ];
    if let Some(hz) = hz {
        fields.push(AdifField::new("FREQ", fathomlogger_core::mhz_string(hz)));
    }
    let optional = [
        ("RST_SENT", rst_sent),
        ("RST_RCVD", rst_rcvd),
        ("STX", stx),
        ("SRX", srx),
        ("CONTEST_ID", contest.map(str::to_string)),
        (TRANSMITTER_FIELD, transmitter.map(|t| t.to_string())),
    ];
    for (name, value) in optional {
        if let Some(value) = value {
            fields.push(AdifField::new(name, value));
        }
    }
    let qso = Qso::from_fields(&fields).map_err(|e| e.to_string())?;
    qso.validate().map_err(|e| e.to_string())?;
    Ok(qso)
}

/// Read every `QSO:` line of `text`. Refuses the whole file, naming the
/// line, when one cannot be read, so an import is all or nothing.
pub fn read_cabrillo(text: &str, digital: Option<&str>) -> Result<CabrilloImport, String> {
    let mut contest = None;
    let mut callsign = None;
    let mut lines = Vec::new();
    let mut excluded = 0;
    let mut started = false;
    for (number, line) in text.lines().enumerate() {
        let Some((tag, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match tag.trim().to_ascii_uppercase().as_str() {
            "START-OF-LOG" => started = true,
            "CONTEST" if !value.is_empty() => contest = Some(value.to_ascii_uppercase()),
            "CALLSIGN" if !value.is_empty() => callsign = Some(value.to_ascii_uppercase()),
            "QSO" => lines.push((number + 1, value.to_string())),
            "X-QSO" => excluded += 1,
            _ => {}
        }
    }
    if !started {
        return Err("not a Cabrillo log: no START-OF-LOG line".into());
    }
    let qsos = lines
        .iter()
        .map(|(number, rest)| {
            qso_line(rest, contest.as_deref(), digital).map_err(|e| format!("line {number}: {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(CabrilloImport {
        contest,
        callsign,
        qsos,
        excluded,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bands_above_ten_meters_go_by_name() {
        let above = Band::ALL.into_iter().filter(|b| *b > Band::M10);
        for band in above {
            let name = band.cabrillo_name().unwrap();
            assert_eq!(frequency(name), Ok((band, None)));
            // What is written for a band reads back as that band.
            let mut log = read_cabrillo(LOG, Some("FT8")).unwrap();
            log.qsos.truncate(1);
            (log.qsos[0].band, log.qsos[0].freq_hz) = (Some(band), None);
            assert_eq!(
                crate::cabrillo::frequency(&log.qsos[0]).as_deref(),
                Some(name)
            );
        }
        assert_eq!(frequency("10G"), Ok((Band::Cm3, None)));
        assert!(frequency("LIGHT").is_err());
    }
    use crate::cabrillo::{write_cabrillo, CabrilloLog};

    fn value(q: &Qso, name: &str) -> Option<String> {
        q.to_fields()
            .into_iter()
            .find(|f| f.name == name)
            .map(|f| f.value)
    }

    const LOG: &str = "START-OF-LOG: 3.0
CALLSIGN: N0CALL
CONTEST: test-sprint
CATEGORY-OPERATOR: SINGLE-OP
QSO: 14025 CW 2026-12-17 1944 N0CALL 599 1 K1ABC 579 MA
QSO:  7000 PH 2026-12-17 1950 N0CALL 59 2 W1AMXY 59 CT 0
X-QSO: 14030 CW 2026-12-17 1955 N0CALL 599 3 K1AMXT 599 NH
QSO: 50 DG 2026-12-17 2001 N0CALL FN31 K1ABC FN42
END-OF-LOG:
";

    #[test]
    fn a_cabrillo_log_reads_back_into_contacts() {
        let log = read_cabrillo(LOG, Some("ft8")).unwrap();
        assert_eq!(log.contest.as_deref(), Some("TEST-SPRINT"));
        assert_eq!(log.callsign.as_deref(), Some("N0CALL"));
        assert_eq!((log.qsos.len(), log.excluded), (3, 1));

        let cw = &log.qsos[0];
        assert_eq!(cw.call.as_str(), "K1ABC");
        assert_eq!(cw.freq_hz, Some(14_025_000));
        assert_eq!(
            (
                cw.rst_sent.as_deref(),
                cw.stx.as_deref(),
                cw.rst_rcvd.as_deref(),
                cw.srx.as_deref()
            ),
            (Some("599"), Some("1"), Some("579"), Some("MA"))
        );
        assert_eq!(value(cw, "CONTEST_ID").as_deref(), Some("TEST-SPRINT"));
        assert_eq!(value(cw, "STATION_CALLSIGN").as_deref(), Some("N0CALL"));

        // 7000 is the bottom of 40 m: the band, not a frequency. The trailing
        // 0 is the transmitter number.
        let ph = &log.qsos[1];
        assert_eq!((ph.band, ph.freq_hz), (Some(Band::M40), None));
        assert_eq!(value(ph, "MODE").as_deref(), Some("SSB"));
        assert_eq!(ph.srx.as_deref(), Some("CT"));
        assert_eq!(ph.adif_value(TRANSMITTER_FIELD), Some("0"));

        let dg = &log.qsos[2];
        assert_eq!(
            (dg.band, value(dg, "MODE").as_deref()),
            (Some(Band::M6), Some("FT8"))
        );
        assert_eq!(
            (dg.rst_sent.as_deref(), dg.stx.as_deref()),
            (None, Some("FN31"))
        );
    }

    #[test]
    fn a_line_that_cannot_be_read_refuses_the_file() {
        let err = read_cabrillo(LOG, None).unwrap_err();
        assert!(err.starts_with("line 8: DG"), "{err}");
        let far = LOG.replace("QSO: 50 DG", "QSO: 99 DG");
        assert!(read_cabrillo(&far, Some("FT8"))
            .unwrap_err()
            .contains("99 MHz"));
        assert!(
            read_cabrillo("QSO: 14025 CW 2026-12-17 1944 N0CALL 599 K1ABC 599\n", None).is_err()
        );
    }

    #[test]
    fn an_export_reads_back_the_same_contacts() {
        let log = read_cabrillo(LOG, Some("FT8")).unwrap();
        let text = write_cabrillo(&CabrilloLog {
            callsign: "N0CALL",
            contest: "TEST-SPRINT",
            category_operator: "SINGLE-OP",
            category_band: "ALL",
            category_power: "LOW",
            category_mode: "MIXED",
            claimed_score: None,
            operators: None,
            grid: None,
            name: None,
            created_by: "test",
            more: &[],
            shape: crate::cabrillo::LineShape::default(),
            left_out: &[],
            qtcs: &[],
            qsos: &log.qsos[..2],
        })
        .unwrap();
        let again = read_cabrillo(&text, None).unwrap();
        assert_eq!(again.qsos.len(), 2);
        for (a, b) in log.qsos.iter().zip(&again.qsos) {
            assert_eq!(
                (
                    &a.call,
                    a.band,
                    a.freq_hz,
                    &a.rst_sent,
                    &a.stx,
                    &a.rst_rcvd,
                    &a.srx
                ),
                (
                    &b.call,
                    b.band,
                    b.freq_hz,
                    &b.rst_sent,
                    &b.stx,
                    &b.rst_rcvd,
                    &b.srx
                )
            );
        }
    }
}
