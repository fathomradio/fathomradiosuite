//! The `REG1TEST;1` file that VHF contests of IARU Region 1 take, as its VHF
//! Handbook 11.01 describes it in section 15.3. One file has one band.

use std::collections::BTreeMap;

use fathomlogger_core::{Band, ContestSession, Grid, Judged, Mode, Multiplier, Qso, UtcDate};

/// The fields the operator fills in, in the order of the file.
pub const EDI_FIELDS: &[&str] = &[
    "PAdr1", "PAdr2", "PSect", "PClub", "RName", "RCall", "RAdr1", "RAdr2", "RPoCo", "RCity",
    "RCoun", "RPhon", "RHBBS", "STXEq", "SPowe", "SRXEq", "SAnte", "SAntH",
];

/// What the file says besides the contacts.
#[derive(Clone, Debug)]
pub struct EdiLog<'a> {
    pub contest: &'a str,
    /// The first and the last day of the contest.
    pub days: (UtcDate, UtcDate),
    pub callsign: &'a str,
    /// The station's locator, for a contact that sent none.
    pub grid: Option<&'a Grid>,
    pub band: Band,
    /// Values by the names of [`EDI_FIELDS`].
    pub fields: &'a BTreeMap<String, String>,
    /// Everyone who operated.
    pub operators: &'a [String],
    pub remarks: &'a str,
}

/// What `PBand` calls a band, or `None` for one the format does not have.
pub fn band_name(band: Band) -> Option<&'static str> {
    Some(match band {
        Band::M6 => "50 MHz",
        Band::M4 => "70 MHz",
        Band::M2 => "145 MHz",
        Band::Cm70 => "435 MHz",
        Band::Cm23 => "1,3 GHz",
        Band::Cm13 => "2,3 GHz",
        Band::Cm9 => "3,4 GHz",
        Band::Cm6 => "5,7 GHz",
        Band::Cm3 => "10 GHz",
        Band::Cm1_25 => "24 GHz",
        Band::Mm6 => "47 GHz",
        Band::Mm4 => "76 GHz",
        Band::Mm2_5 => "122 GHz",
        Band::Mm2 => "134 GHz",
        Band::Mm1 => "248 GHz",
        _ => return None,
    })
}

/// The mode code of a contact with the same mode on both sides.
fn mode_code(qso: &Qso) -> char {
    match &qso.mode {
        None => '0',
        Some(Mode::Ssb | Mode::Usb | Mode::Lsb) => '1',
        Some(Mode::Cw) => '2',
        Some(Mode::Am) => '5',
        Some(Mode::Fm) => '6',
        Some(Mode::Other(name)) => match name.as_str() {
            "SSTV" => '8',
            "ATV" => '9',
            "DIGITALVOICE" => '0',
            _ => '7',
        },
        Some(_) => '7',
    }
}

/// The file for one band of `session`.
///
/// # Errors
///
/// What is missing: contacts, a locator, or characters the format has.
pub fn write_edi(log: &EdiLog<'_>, session: &ContestSession) -> Result<String, String> {
    let name = band_name(log.band).ok_or("an EDI file has no name for that band")?;
    let session = session.on_band(log.band);
    let judged = session.judged();
    let mut order: Vec<usize> = (0..judged.len()).collect();
    let qsos = session.qsos();
    order.sort_by_key(|&i| (qsos[i].qso_date, qsos[i].time_on));
    let sent_from = order.iter().find_map(|&i| judged[i].sent.grid.as_ref());
    let grid = sent_from
        .or(log.grid)
        .ok_or("set the grid square in Settings first")?;
    if order.is_empty() {
        return Err("no contacts to export".into());
    }
    let count = |of: fn(&Judged) -> bool| judged.iter().filter(|j| of(j)).count() as u64;
    let points: u64 = judged.iter().filter_map(|j| j.points).map(u64::from).sum();
    let fields = |tag: &str| log.fields.get(tag).map_or("", |v| v.trim());
    let mut out = String::from("[REG1TEST;1]\r\n");
    let mut line = |tag: &str, value: &str| -> Result<(), String> {
        out.push_str(&format!("{tag}={}\r\n", plain(tag, value)?));
        Ok(())
    };
    line("TName", log.contest)?;
    let (from, until) = (log.days.0.to_adif(), log.days.1.to_adif());
    line("TDate", &format!("{from};{until}"))?;
    line("PCall", &log.callsign.to_ascii_uppercase())?;
    line("PWWLo", grid.as_str())?;
    let told = order.last().map(|&i| judged[i].sent.rest.as_str());
    line("PExch", told.unwrap_or(""))?;
    for tag in ["PAdr1", "PAdr2", "PSect"] {
        line(tag, fields(tag))?;
    }
    line("PBand", name)?;
    for tag in [
        "PClub", "RName", "RCall", "RAdr1", "RAdr2", "RPoCo", "RCity", "RCoun", "RPhon", "RHBBS",
    ] {
        let given = fields(tag);
        let own = tag == "RCall" && given.is_empty();
        line(tag, if own { log.callsign } else { given })?;
    }
    // Everyone but the operator already named, in two lines.
    let named = match fields("RCall") {
        "" => log.callsign,
        call => call,
    };
    let others: Vec<&str> = log
        .operators
        .iter()
        .map(String::as_str)
        .filter(|c| !c.eq_ignore_ascii_case(named))
        .collect();
    let (first, second) = others.split_at(others.len().min(6));
    line("MOpe1", &first.join(";"))?;
    line("MOpe2", &second.join(";"))?;
    for tag in ["STXEq", "SPowe", "SRXEq", "SAnte", "SAntH"] {
        line(tag, fields(tag))?;
    }
    let valid = count(|j| j.points.is_some());
    let times = session.band_times(log.band);
    line("CQSOs", &format!("{valid};{times}"))?;
    line("CQSOP", &points.to_string())?;
    let kinds: [(&str, &str, u64, &[Multiplier]); 3] = [
        (
            "CWWLs",
            "CWWLB",
            count(|j| j.new_square),
            &[Multiplier::Grid],
        ),
        (
            "CExcs",
            "CExcB",
            count(|j| j.new_exchange),
            &[Multiplier::List],
        ),
        (
            "CDXCs",
            "CDXCB",
            count(|j| j.new_country),
            &[Multiplier::Dxcc, Multiplier::Country],
        ),
    ];
    for (many, bonus, found, kind) in kinds {
        let each = u64::from(session.bonus_for(kind));
        line(many, &format!("{found};{each};1"))?;
        line(bonus, &(found * each).to_string())?;
    }
    line("CToSc", &session.score().total.to_string())?;
    let mut far: Option<(f64, usize)> = None;
    for &i in &order {
        if let (Some(_), Some(theirs)) = (judged[i].points, &judged[i].received.grid) {
            let km = grid.km_to(theirs);
            if far.is_none_or(|(most, _)| km > most) {
                far = Some((km, i));
            }
        }
    }
    let best = far.and_then(|(km, i)| {
        let theirs = judged[i].received.grid.as_ref()?;
        let call = qsos[i].call.as_str();
        Some(format!("{call};{};{}", theirs.as_str(), km as u64 + 1))
    });
    line("CODXC", best.as_deref().unwrap_or(";;"))?;
    out.push_str("[Remarks]\r\n");
    for remark in log.remarks.lines() {
        for row in wrapped(&plain("the soapbox", remark)?) {
            out.push_str(&row);
            out.push_str("\r\n");
        }
    }
    out.push_str(&format!("[QSORecords;{}]\r\n", order.len()));
    for &i in &order {
        out.push_str(&record(&qsos[i], &judged[i]));
        out.push_str("\r\n");
    }
    Ok(out)
}

fn record(qso: &Qso, judged: &Judged) -> String {
    let number = |n: Option<u32>| n.map_or(String::new(), |n| format!("{n:03}"));
    let new = |is: bool| if is { "N" } else { "" };
    let report = |r: &Option<String>| r.as_deref().unwrap_or("").trim().to_string();
    [
        qso.qso_date.to_adif()[2..].to_string(),
        qso.time_on.to_cabrillo(),
        qso.call.as_str().to_string(),
        mode_code(qso).to_string(),
        report(&qso.rst_sent),
        number(judged.sent.number),
        report(&qso.rst_rcvd),
        number(judged.received.number),
        judged.received.rest.clone(),
        judged
            .received
            .grid
            .as_ref()
            .map_or("", |g| g.as_str())
            .to_string(),
        judged.points.unwrap_or(0).to_string(),
        new(judged.new_exchange).to_string(),
        new(judged.new_square).to_string(),
        new(judged.new_country).to_string(),
        if judged.dupe { "D" } else { "" }.to_string(),
    ]
    .join(";")
}

/// The format has only the characters a typewriter has.
fn plain(tag: &str, value: &str) -> Result<String, String> {
    match value.chars().find(|c| !(' '..='~').contains(c)) {
        Some(c) => Err(format!(
            "an EDI file cannot have `{c}` in {tag}: write it with plain letters"
        )),
        None => Ok(value.trim().to_string()),
    }
}

/// Lines of at most 75 characters, broken between words.
fn wrapped(text: &str) -> Vec<String> {
    let mut rows = vec![String::new()];
    for word in text.split_whitespace() {
        let last = rows.last_mut().expect("never empty");
        if last.is_empty() {
            last.push_str(word);
        } else if last.len() + 1 + word.len() <= 75 {
            last.push(' ');
            last.push_str(word);
        } else {
            rows.push(word.to_string());
        }
    }
    rows
}
