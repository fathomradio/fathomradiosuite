use std::collections::BTreeMap;

use fathomlogger_core::{letters_for, Band, ContestDefinition, Qso, QtcSeries, TRANSMITTER_FIELD};

/// Header fields for a Cabrillo 3.0 contest file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CabrilloLog<'a> {
    pub callsign: &'a str,
    pub contest: &'a str,
    pub category_operator: &'a str,
    pub category_band: &'a str,
    pub category_power: &'a str,
    pub category_mode: &'a str,
    pub claimed_score: Option<u64>,
    pub operators: Option<&'a str>,
    pub grid: Option<&'a str>,
    pub name: Option<&'a str>,
    pub created_by: &'a str,
    /// More header lines, such as `LOCATION` or `CATEGORY-ASSISTED`, in the
    /// order they are written. One with no value is left out.
    pub more: &'a [(&'a str, String)],
    pub shape: LineShape,
    pub qsos: &'a [Qso],
    /// Indexes into `qsos` the contest does not count, written as `X-QSO`.
    pub left_out: &'a [usize],
    /// QTC series, written after the contacts.
    pub qtcs: &'a [QtcSeries],
}

/// What a contest puts on a `QSO:` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineShape {
    /// A signal report comes before each exchange.
    pub report: bool,
    /// A contact without both exchanges is refused, not written with `-`.
    pub exchange: bool,
    /// FM is written as `PH` and RTTY as `DG`.
    pub three_modes: bool,
    /// The number of the transmitter ends the line.
    pub transmitter: bool,
    /// What is written for a mode, when it is not the usual letters.
    pub modes: BTreeMap<String, String>,
    /// The report is the whole exchange, so nothing follows it.
    pub report_alone: bool,
}

impl LineShape {
    /// The lines a contest's definition asks for.
    pub fn of(definition: &ContestDefinition) -> Self {
        Self {
            report: definition.report,
            exchange: definition.parts.iter().any(|p| !p.optional),
            three_modes: definition.three_modes,
            transmitter: false,
            modes: definition.cabrillo_modes.clone(),
            report_alone: definition.report && definition.exchange == ["report"],
        }
    }
}

impl LineShape {
    /// Ends each line with the transmitter's number when a contact has one.
    pub fn numbered(mut self, qsos: &[Qso]) -> Self {
        self.transmitter = qsos
            .iter()
            .any(|q| q.adif_value(TRANSMITTER_FIELD).is_some());
        self
    }
}

impl Default for LineShape {
    fn default() -> Self {
        Self {
            report: true,
            exchange: false,
            three_modes: false,
            transmitter: false,
            modes: BTreeMap::new(),
            report_alone: false,
        }
    }
}

pub fn write_cabrillo(log: &CabrilloLog<'_>) -> Result<String, String> {
    if log.qsos.is_empty() {
        return Err("no contacts to export".into());
    }
    let mut out = String::new();
    push(&mut out, "START-OF-LOG", "3.0");
    push(&mut out, "CREATED-BY", log.created_by);
    push(&mut out, "CALLSIGN", log.callsign);
    push(&mut out, "CONTEST", log.contest);
    push(&mut out, "CATEGORY-OPERATOR", log.category_operator);
    push(&mut out, "CATEGORY-BAND", log.category_band);
    push(&mut out, "CATEGORY-POWER", log.category_power);
    push(&mut out, "CATEGORY-MODE", log.category_mode);
    if let Some(score) = log.claimed_score {
        push(&mut out, "CLAIMED-SCORE", &score.to_string());
    }
    if let Some(operators) = log.operators {
        push(&mut out, "OPERATORS", operators);
    }
    if let Some(grid) = log.grid {
        push(&mut out, "GRID-LOCATOR", grid);
    }
    if let Some(name) = log.name {
        push(&mut out, "NAME", name);
    }
    for (key, value) in log.more {
        for line in value.lines().map(str::trim).filter(|l| !l.is_empty()) {
            push(&mut out, key, line);
        }
    }
    let mut order: Vec<usize> = (0..log.qsos.len()).collect();
    order.sort_by_key(|&i| (log.qsos[i].qso_date, log.qsos[i].time_on));
    for index in order {
        let qso = &log.qsos[index];
        let left_out = log.left_out.contains(&index);
        let line = match qso_line(log.callsign, qso, &log.shape) {
            Ok(line) => line,
            // What does not count need not be complete.
            Err(_) if left_out => continue,
            Err(e) => return Err(format!("contact {} ({}): {e}", index + 1, qso.call)),
        };
        if left_out {
            out.push_str("X-");
        }
        out.push_str(&line);
        out.push('\n');
    }
    for series in log.qtcs {
        for line in qtc_lines(log.callsign, series)? {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out.push_str("END-OF-LOG:\n");
    Ok(out)
}

/// `CATEGORY-MODE` for a set of contacts: the one mode they share, or `MIXED`.
pub fn category_mode(qsos: &[Qso]) -> &'static str {
    let mut modes = qsos
        .iter()
        .filter_map(|q| q.mode.as_ref())
        .map(|mode| match mode.cabrillo() {
            "PH" => "SSB",
            "RY" => "RTTY",
            "DG" => "DIGI",
            other => other,
        });
    let first = modes.next().unwrap_or("MIXED");
    if modes.all(|mode| mode == first) {
        first
    } else {
        "MIXED"
    }
}

fn push(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(": ");
    out.push_str(value);
    out.push('\n');
}

/// The `freq` field: kilohertz on HF, and the band's name above that.
pub(crate) fn frequency(qso: &Qso) -> Option<String> {
    let band = qso.band.or_else(|| qso.freq_hz.and_then(Band::from_hz));
    if let Some(name) = band.and_then(Band::cabrillo_name) {
        return Some(name.into());
    }
    qso.freq_hz
        .map(|hz| hz.saturating_add(500) / 1000)
        .or_else(|| band.map(Band::cabrillo_khz))
        .filter(|khz| *khz > 0)
        .map(|khz| khz.to_string())
}

fn qso_line(entrant: &str, qso: &Qso, shape: &LineShape) -> Result<String, String> {
    qso.validate().map_err(|e| e.to_string())?;
    let freq = frequency(qso).ok_or("missing frequency or band")?;
    let mode = match &qso.mode {
        None => return Err("missing MODE".into()),
        Some(fathomlogger_core::Mode::Other(_)) => return Err("unknown MODE".into()),
        Some(mode) => letters_for(&shape.modes, qso).unwrap_or_else(|| match mode.cabrillo() {
            "FM" if shape.three_modes => "PH",
            "RY" if shape.three_modes => "DG",
            code => code,
        }),
    };
    let filled = |v: &'_ Option<String>| v.clone().filter(|v| !v.trim().is_empty());
    let report = |value: &Option<String>, name: &str| match filled(value) {
        _ if !shape.report => Ok(String::new()),
        Some(report) => Ok(format!("{report} ")),
        None => Err(format!("missing {name}")),
    };
    let sent = report(&qso.rst_sent, "RST_SENT")?;
    let rcvd = report(&qso.rst_rcvd, "RST_RCVD")?;
    let exchange = |value: &Option<String>, which: &str| match filled(value) {
        Some(text) => Ok(text),
        None if shape.exchange || !shape.report => Err(format!("missing the exchange {which}")),
        None if shape.report_alone => Ok(String::new()),
        None => Ok("-".to_string()),
    };
    let stx = exchange(&qso.stx, "sent")?;
    let srx = exchange(&qso.srx, "received")?;
    if stx.contains(['\r', '\n']) || srx.contains(['\r', '\n']) {
        return Err("line break in exchange".into());
    }
    let transmitter = match qso.adif_value(TRANSMITTER_FIELD) {
        _ if !shape.transmitter => "",
        Some("1") => " 1",
        _ => " 0",
    };
    Ok(format!(
        "QSO: {freq} {mode} {} {} {entrant} {} {} {}{transmitter}",
        qso.qso_date.to_cabrillo(),
        qso.time_on.to_cabrillo(),
        format!("{sent}{stx}").trim_end(),
        qso.call.as_str(),
        format!("{rcvd}{srx}").trim_end()
    )
    .to_uppercase())
}

/// One line for each QTC of a series, by the rules of the WAE DX Contest: the
/// station that took it comes first, and then the one that sent it.
fn qtc_lines(entrant: &str, series: &QtcSeries) -> Result<Vec<String>, String> {
    series
        .check()
        .map_err(|e| format!("QTC series with {}: {e}", series.call))?;
    let khz = series
        .freq_hz
        .map(|hz| hz.saturating_add(500) / 1000)
        .or(series.band.map(Band::cabrillo_khz))
        .unwrap_or(0);
    let (taker, sender) = if series.sent {
        (series.call.as_str(), entrant)
    } else {
        (entrant, series.call.as_str())
    };
    let head = format!(
        "QTC: {khz} {} {} {} {taker} {}/{} {sender}",
        series.mode,
        series.date.to_cabrillo(),
        series.time.to_cabrillo(),
        series.number,
        series.lines.len()
    );
    let lines = series.lines.iter();
    Ok(lines
        .map(|l| format!("{head} {} {} {}", l.time, l.call, l.number).to_uppercase())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{Callsign, Mode, UtcDate, UtcTime};

    #[test]
    fn writes_a_cw_qso_line() {
        let mut qso = Qso::new(
            Callsign::parse("K1AMXT").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        assert!(qso_line("N0CALL", &qso, &LineShape::default())
            .unwrap_err()
            .contains("frequency"));
        qso.band = Some(Band::M20);
        assert!(qso_line("N0CALL", &qso, &LineShape::default())
            .unwrap_err()
            .contains("MODE"));
        qso.mode = Some(Mode::Cw);
        qso.freq_hz = Some(14_025_000);
        assert!(qso_line("N0CALL", &qso, &LineShape::default())
            .unwrap_err()
            .contains("RST_SENT"));
        qso.rst_sent = Some("599".into());
        assert!(qso_line("N0CALL", &qso, &LineShape::default())
            .unwrap_err()
            .contains("RST_RCVD"));
        qso.rst_rcvd = Some("599".into());
        qso.stx = Some("001".into());
        qso.srx = Some("002".into());
        let text = write_cabrillo(&CabrilloLog {
            callsign: "N0CALL",
            contest: "TEST",
            category_operator: "SINGLE-OP",
            category_band: "ALL",
            category_power: "LOW",
            category_mode: "CW",
            claimed_score: Some(2),
            operators: Some("N0CALL"),
            grid: Some("FN31"),
            name: None,
            created_by: "FathomLogger 0.1.0",
            more: &[],
            shape: LineShape::default(),
            left_out: &[],
            qtcs: &[],
            qsos: &[qso],
        })
        .unwrap();
        assert!(text.contains("START-OF-LOG: 3.0"));
        assert!(text.contains("QSO: 14025 CW 2026-12-17 1944 N0CALL 599 001 K1AMXT 599 002"));
        assert!(text.ends_with("END-OF-LOG:\n"));
    }

    fn contact(call: &str, time: &str, band: Band, mode: Mode, got: &str) -> Qso {
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20270123").unwrap(),
            UtcTime::parse_adif(time).unwrap(),
        );
        (qso.band, qso.mode) = (Some(band), Some(mode));
        (qso.stx, qso.srx) = (Some("3O AL".into()), Some(got.into()));
        qso
    }

    #[test]
    fn a_field_day_log_has_no_reports_runs_in_time_order_and_names_vhf_bands() {
        let qsos = [
            contact("K1ABD", "2140", Band::M6, Mode::Fm, "1H EMA"),
            contact("K1ABC", "2131", Band::M20, Mode::Rtty, "2M CT"),
            contact("W1AMXY", "2135", Band::M20, Mode::Ft8, "1H CT"),
        ];
        let more = [
            ("LOCATION", "AL".to_string()),
            ("CLUB", String::new()),
            ("SOAPBOX", "Cold.\nFun.".to_string()),
        ];
        let mut log = CabrilloLog {
            callsign: "N0CALL",
            contest: "WFD",
            category_operator: "SINGLE-OP",
            category_band: "ALL",
            category_power: "LOW",
            category_mode: "MIXED",
            claimed_score: None,
            operators: None,
            grid: None,
            name: None,
            created_by: "FathomLogger",
            more: &more,
            shape: LineShape {
                report: false,
                exchange: true,
                three_modes: true,
                transmitter: true,
                modes: BTreeMap::new(),
                report_alone: false,
            },
            qsos: &qsos,
            left_out: &[2],
            qtcs: &[],
        };
        let text = write_cabrillo(&log).unwrap();
        assert!(
            text.contains("LOCATION: AL\nSOAPBOX: Cold.\nSOAPBOX: Fun.\n"),
            "{text}"
        );
        let lines: Vec<&str> = text.lines().filter(|l| l.contains("QSO: ")).collect();
        assert_eq!(
            lines,
            [
                "QSO: 14000 DG 2027-01-23 2131 N0CALL 3O AL K1ABC 2M CT 0",
                "X-QSO: 14000 DG 2027-01-23 2135 N0CALL 3O AL W1AMXY 1H CT 0",
                "QSO: 50 PH 2027-01-23 2140 N0CALL 3O AL K1ABD 1H EMA 0",
            ]
        );
        let mut blank = qsos.clone();
        blank[0].srx = None;
        log.qsos = &blank;
        assert_eq!(
            write_cabrillo(&log).unwrap_err(),
            "contact 1 (K1ABD): missing the exchange received"
        );
        assert_eq!(category_mode(&qsos[2..]), "DIGI");
    }

    #[test]
    fn a_contest_that_may_have_a_report_alone_leaves_a_dash() {
        let definitions = fathomlogger_core::builtin_contests();
        let shape = |id: &str| LineShape::of(definitions.iter().find(|d| d.id == id).unwrap());
        let mut qso = Qso::new(
            Callsign::parse("F5ABC").unwrap(),
            UtcDate::parse_adif("20261204").unwrap(),
            UtcTime::parse_adif("2210").unwrap(),
        );
        qso.freq_hz = Some(1_825_000);
        qso.mode = Some(Mode::Cw);
        qso.rst_sent = Some("599".into());
        qso.rst_rcvd = Some("579".into());
        qso.stx = Some("CT".into());
        assert_eq!(
            qso_line("N0CALL", &qso, &shape("ARRL-160")).unwrap(),
            "QSO: 1825 CW 2026-12-04 2210 N0CALL 599 CT F5ABC 579 -"
        );
        assert!(qso_line("N0CALL", &qso, &shape("CQ-160-CW")).is_err());
        // Nothing but reports, and PSK by the sponsor's own letters.
        (qso.stx, qso.mode) = (None, Some(Mode::parse("FT4")));
        (qso.rst_sent, qso.rst_rcvd) = (Some("-16".into()), Some("+02".into()));
        qso.freq_hz = Some(3_576_000);
        assert_eq!(
            qso_line("N0CALL", &qso, &shape("RSGB-FT4")).unwrap(),
            "QSO: 3576 DG 2026-12-04 2210 N0CALL -16 F5ABC +02"
        );
        let data = definitions.iter().filter(|d| d.id == "RSGB-80M-CC");
        let data = LineShape::of(
            data.into_iter()
                .find(|d| !d.cabrillo_modes.is_empty())
                .unwrap(),
        );
        (qso.stx, qso.srx) = (Some("001".into()), Some("002".into()));
        for (mode, code) in [("PSK", "PS"), ("RTTY", "RY")] {
            qso.mode = Some(Mode::parse(mode));
            let line = qso_line("N0CALL", &qso, &data).unwrap();
            assert!(line.starts_with(&format!("QSO: 3576 {code} ")), "{line}");
        }
        // Letters by the speed of PSK, which is an ADIF submode.
        qso.mode = Some(Mode::parse("PSK"));
        for (submode, code) in [("PSK31", "PS"), ("PSK63", "PM"), ("PSK125", "PO")] {
            qso.submode = Some(submode.into());
            let line = qso_line("N0CALL", &qso, &shape("RUS-WW-PSK")).unwrap();
            assert!(line.starts_with(&format!("QSO: 3576 {code} ")), "{line}");
        }
    }
}
