//! The file a summit chaser uploads: SOTA CSV version 2.
//!
//! One line for each contact: `V2`, own call, own summit or nothing, date as
//! `DD/MM/YYYY`, UTC time as `HHMM`, band, mode, the other call, its summit and a note.

use std::collections::BTreeSet;

use crate::{Band, Callsign, DomainError, Mode, ModeFamily, Qso, SotaRole, SummitRef};

/// One contact with a station on a summit, as the operator may still change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummitChase {
    pub qso: Qso,
    pub summit: SummitRef,
    /// The operator's own summit, for a contact between two summits.
    pub own: Option<SummitRef>,
    /// The same summit was already worked that UTC day, so it scores nothing.
    pub again: bool,
}

/// The contacts with summits in `qsos`, which are oldest first. A contact
/// made as an activator with a station that is on no summit is not one.
pub fn summit_chases(qsos: &[Qso]) -> Vec<SummitChase> {
    let mut worked = BTreeSet::new();
    qsos.iter()
        .filter_map(|qso| {
            let sota = qso.activity().ok()?.sota?;
            if sota.role == SotaRole::Activator {
                return None;
            }
            let summit = sota.their_summit?;
            let again = !worked.insert((qso.qso_date, summit.as_str().to_string()));
            Some(SummitChase {
                qso: qso.clone(),
                summit,
                own: sota.my_summit,
                again,
            })
        })
        .collect()
}

/// The summit site's name for a band. None for those whose name in the file
/// was not found described.
fn band(band: Band) -> Option<&'static str> {
    Some(match band {
        Band::M160 => "1.8MHz",
        Band::M80 => "3.5MHz",
        Band::M60 => "5MHz",
        Band::M40 => "7MHz",
        Band::M30 => "10MHz",
        Band::M20 => "14MHz",
        Band::M17 => "18MHz",
        Band::M15 => "21MHz",
        Band::M12 => "24MHz",
        Band::M10 => "28MHz",
        Band::M6 => "50MHz",
        Band::M2 => "144MHz",
        Band::Cm70 => "433MHz",
        Band::M1_25 | Band::Cm33 | Band::Cm23 => return None,
    })
}

fn mode(mode: &Mode) -> &'static str {
    match mode.as_adif().to_ascii_uppercase().as_str() {
        "CW" => "CW",
        "SSB" | "USB" | "LSB" => "SSB",
        "FM" => "FM",
        "AM" => "AM",
        "DIGITALVOICE" | "C4FM" | "DMR" | "DSTAR" => "DV",
        _ if mode.family() == ModeFamily::Digital => "Data",
        _ => "Other",
    }
}

/// A note. The site splits at every comma and takes no quotes, and a
/// spreadsheet must not take a note for a formula.
fn cell(text: &str) -> String {
    let text: String = text
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, ',' | '"') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let text: Vec<&str> = text.split_whitespace().collect();
    text.join(" ")
        .trim_start_matches(['=', '+', '-', '@', ' '])
        .to_string()
}

/// The file. `own` is used for a contact that names no station call.
///
/// # Errors
///
/// A contact has no band or mode, or no own call is known.
pub fn chaser_csv(chases: &[SummitChase], own: Option<&Callsign>) -> Result<String, DomainError> {
    let mut out = String::new();
    for chase in chases {
        let qso = &chase.qso;
        let lacks = |what: &str| {
            let call = qso.call.as_str();
            DomainError::Message(format!("the contact with {call} has no {what}"))
        };
        let station = qso.station_call.as_ref().or(own);
        let heard_on = qso
            .band
            .or_else(|| qso.freq_hz.and_then(Band::from_hz))
            .ok_or_else(|| lacks("band"))?;
        let (date, time) = (qso.qso_date, qso.time_on);
        let line = [
            "V2".to_string(),
            station
                .ok_or_else(|| lacks("station call"))?
                .as_str()
                .into(),
            chase.own.as_ref().map_or("", |s| s.as_str()).into(),
            format!("{:02}/{:02}/{:04}", date.day(), date.month(), date.year()),
            format!("{:02}{:02}", time.hour(), time.minute()),
            band(heard_on)
                .ok_or_else(|| {
                    let (call, band) = (qso.call.as_str(), heard_on.as_adif());
                    DomainError::Message(format!(
                        "the contact with {call} is on {band}, which this file cannot name. Leave it out"
                    ))
                })?
                .into(),
            mode(qso.mode.as_ref().ok_or_else(|| lacks("mode"))?).into(),
            qso.call.as_str().into(),
            chase.summit.as_str().into(),
            cell(qso.comment.as_deref().unwrap_or("")),
        ];
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UtcDate, UtcTime};

    fn qso(call: &str, date: &str, time: &str, theirs: &str, mine: &str) -> Qso {
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif(date).unwrap(),
            UtcTime::parse_adif(time).unwrap(),
        );
        qso.freq_hz = Some(14_062_000);
        qso.mode = Some(Mode::Cw);
        if !theirs.is_empty() {
            (qso.sig, qso.sig_info) = (Some("SOTA".into()), Some(theirs.into()));
        }
        if !mine.is_empty() {
            (qso.my_sig, qso.my_sig_info) = (Some("SOTA".into()), Some(mine.into()));
        }
        qso
    }

    #[test]
    fn chases_are_listed_with_repeats_of_the_day_and_written_as_version_two() {
        let mut first = qso("K1ABC/P", "20261231", "2359", "W1/AA-001", "");
        first.comment = Some("=TNX, \"Tim\"\nQRP".into());
        let log = [
            first,
            qso("K1ABD", "20270101", "0001", "W1/AA-001", ""),
            qso("K1AMXT", "20270101", "0002", "W1/AA-001", "W1/AA-002"),
            // From a summit to a station at home, and no summit at all.
            qso("W1AMXY", "20270101", "0003", "", "W1/AA-002"),
            qso("W1AMXT", "20270101", "0004", "", ""),
        ];
        let chases = summit_chases(&log);
        assert_eq!(
            chases.iter().map(|c| c.again).collect::<Vec<_>>(),
            [false, false, true]
        );
        let own = Callsign::parse("N0CALL").unwrap();
        assert_eq!(
            chaser_csv(&chases, Some(&own)).unwrap(),
            "V2,N0CALL,,31/12/2026,2359,14MHz,CW,K1ABC/P,W1/AA-001,TNX Tim QRP\r\n\
             V2,N0CALL,,01/01/2027,0001,14MHz,CW,K1ABD,W1/AA-001,\r\n\
             V2,N0CALL,W1/AA-002,01/01/2027,0002,14MHz,CW,K1AMXT,W1/AA-001,\r\n"
        );
        assert!(chaser_csv(&chases, None).is_err());
        let mut high = chases[1].clone();
        high.qso.freq_hz = Some(1_296_100_000);
        let why = chaser_csv(&[high], Some(&own)).unwrap_err().to_string();
        assert!(why.contains("K1ABD is on 23CM"), "{why}");
        let mut bare = chases[1].clone();
        bare.qso.mode = None;
        assert!(chaser_csv(&[bare], Some(&own)).is_err());
    }
}
