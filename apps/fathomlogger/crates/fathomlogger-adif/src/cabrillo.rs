use fathomlogger_core::Qso;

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
    pub qsos: &'a [Qso],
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
    for (index, qso) in log.qsos.iter().enumerate() {
        let line = qso_line(log.callsign, qso)
            .map_err(|e| format!("contact {} ({}): {e}", index + 1, qso.call))?;
        out.push_str(&line);
        out.push('\n');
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
            "DG" => "DIGITAL",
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

fn qso_line(entrant: &str, qso: &Qso) -> Result<String, String> {
    qso.validate().map_err(|e| e.to_string())?;
    let khz = qso
        .freq_hz
        .map(|hz| hz.saturating_add(500) / 1000)
        .or_else(|| qso.band.map(|band| band.cabrillo_khz()))
        .filter(|khz| *khz > 0)
        .ok_or("missing frequency or band")?;
    let mode = match &qso.mode {
        None => return Err("missing MODE".into()),
        Some(fathomlogger_core::Mode::Other(_)) => return Err("unknown MODE".into()),
        Some(mode) => mode.cabrillo(),
    };
    let sent = qso
        .rst_sent
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .ok_or("missing RST_SENT")?;
    let rcvd = qso
        .rst_rcvd
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .ok_or("missing RST_RCVD")?;
    let stx = qso.stx.as_deref().unwrap_or("-");
    let srx = qso.srx.as_deref().unwrap_or("-");
    if stx.contains(['\r', '\n']) || srx.contains(['\r', '\n']) {
        return Err("line break in exchange".into());
    }
    Ok(format!(
        "QSO: {khz} {mode} {} {} {entrant} {sent} {stx} {} {rcvd} {srx}",
        qso.qso_date.to_cabrillo(),
        qso.time_on.to_cabrillo(),
        qso.call.as_str()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{Band, Callsign, Mode, Qso, UtcDate, UtcTime};

    #[test]
    fn writes_a_cw_qso_line() {
        let mut qso = Qso::new(
            Callsign::parse("K1AMXT").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        assert!(qso_line("N0CALL", &qso).unwrap_err().contains("frequency"));
        qso.band = Some(Band::M20);
        assert!(qso_line("N0CALL", &qso).unwrap_err().contains("MODE"));
        qso.mode = Some(Mode::Cw);
        qso.freq_hz = Some(14_025_000);
        assert!(qso_line("N0CALL", &qso).unwrap_err().contains("RST_SENT"));
        qso.rst_sent = Some("599".into());
        assert!(qso_line("N0CALL", &qso).unwrap_err().contains("RST_RCVD"));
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
            qsos: &[qso],
        })
        .unwrap();
        assert!(text.contains("START-OF-LOG: 3.0"));
        assert!(text.contains("QSO: 14025 CW 2026-12-17 1944 N0CALL 599 001 K1AMXT 599 002"));
        assert!(text.ends_with("END-OF-LOG:\n"));
    }
}
