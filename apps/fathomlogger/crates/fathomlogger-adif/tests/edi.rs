//! An EDI file against the format's own description, with made-up calls.

use std::collections::BTreeMap;

use fathomlogger_adif::{write_edi, EdiLog};
use fathomlogger_core::{
    builtin_contests, Band, Callsign, ContestSession, Grid, Home, Mode, Qso, UtcDate, UtcTime,
};

fn session(name: &str) -> ContestSession {
    let mut all = builtin_contests().into_iter();
    let mut rules = all
        .find(|d| d.name.as_deref() == Some(name))
        .unwrap()
        .rules();
    rules.home = Some(Home {
        call: "N0CALL".into(),
        prefix: "G".into(),
        continent: "EU".into(),
    });
    ContestSession::new(rules)
}

/// Call, time, band, mode, exchanges sent and received.
type Contact = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

fn qso((call, time, band, mode, sent, got): Contact) -> Qso {
    let mut qso = Qso::new(
        Callsign::parse(call).unwrap(),
        UtcDate::parse_adif("20270105").unwrap(),
        UtcTime::parse_adif(time).unwrap(),
    );
    qso.band = Some(Band::parse(band).unwrap());
    qso.mode = Some(Mode::parse(mode));
    qso.rst_sent = Some("59".into());
    qso.rst_rcvd = Some("57".into());
    qso.stx = Some(sent.into());
    qso.srx = Some(got.into());
    let (prefix, dxcc) = if call.starts_with('F') {
        ("F", 227)
    } else {
        ("G", 223)
    };
    qso.dxcc = Some(dxcc);
    qso.set_adif_value("APP_FATHOMLOGGER_PREFIX", Some(prefix));
    qso
}

fn write(session: &ContestSession, band: &str, remarks: &str) -> Result<String, String> {
    let fields = [
        ("PSect", "AR"),
        ("SPowe", "100"),
        ("RHBBS", "n0call@example.com"),
    ];
    let fields: BTreeMap<String, String> =
        fields.map(|(k, v)| (k.to_string(), v.to_string())).into();
    let day = UtcDate::parse_adif("20270105").unwrap();
    let log = EdiLog {
        contest: "Test",
        days: (day, day),
        callsign: "N0CALL",
        grid: Some(&Grid::parse("IO91WM").unwrap()),
        band: Band::parse(band).unwrap(),
        fields: &fields,
        operators: &["N0CALL".into(), "K1ABC".into()],
        remarks,
    };
    write_edi(&log, session)
}

fn value<'a>(text: &'a str, tag: &str) -> &'a str {
    let mut lines = text.split("\r\n");
    let found = lines.find_map(|l| l.strip_prefix(tag)?.strip_prefix('='));
    found.unwrap_or_else(|| panic!("no {tag} in {text}"))
}

#[test]
fn a_band_has_its_records_and_the_claimed_score() {
    let mut session = session("RSGB 70 MHz Trophy");
    for contact in [
        ("G3ABC", "2005", "4M", "CW", "002 IO91WM EN", "7 IO91WM CB"),
        ("F5ABC", "2001", "4M", "SSB", "001 IO91WM EN", "12 JN18AA"),
        (
            "G3ABC/P",
            "2010",
            "4M",
            "FM",
            "003 IO91WM EN",
            "9 IO91WM CB",
        ),
        ("G3ABD", "2011", "2M", "FM", "001 IO91WM EN", "9 IO91WM CB"),
    ] {
        session.log(qso(contact));
    }
    let text = write(&session, "4M", "One line").unwrap();
    assert!(text.starts_with("[REG1TEST;1]\r\nTName=Test\r\nTDate=20270105;20270105\r\n"));
    assert!(text.ends_with("\r\n") && !text.replace("\r\n", "").contains('\n'));
    for (tag, expected) in [
        ("PCall", "N0CALL"),
        ("PWWLo", "IO91WM"),
        ("PExch", "EN"),
        ("PSect", "AR"),
        ("PBand", "70 MHz"),
        ("RCall", "N0CALL"),
        ("MOpe1", "K1ABC"),
        ("SPowe", "100"),
        ("CQSOs", "2;1"),
        ("CWWLs", "2;200;1"),
        ("CWWLB", "400"),
        ("CExcs", "1;200;1"),
        ("CDXCs", "2;200;1"),
        ("CDXCB", "400"),
    ] {
        assert_eq!(value(&text, tag), expected, "{tag}");
    }
    let points: u32 = value(&text, "CQSOP").parse().unwrap();
    assert_eq!(value(&text, "CToSc"), (points + 1000).to_string());
    assert!(value(&text, "CODXC").starts_with("F5ABC;JN18AA;"));
    let (_, records) = text.split_once("[QSORecords;3]\r\n").unwrap();
    let records: Vec<&str> = records.trim_end().split("\r\n").collect();
    // In the order of the clock, with the repeat marked and without points.
    let far = format!(
        "270105;2001;F5ABC;1;59;001;57;012;;JN18AA;{};;N;N;",
        points - 1
    );
    assert_eq!(
        records,
        [
            far.as_str(),
            "270105;2005;G3ABC;2;59;002;57;007;CB;IO91WM;1;N;N;N;",
            "270105;2010;G3ABC/P;6;59;003;57;009;CB;IO91WM;0;;;;D",
        ]
    );
}

#[test]
fn a_file_has_only_the_characters_of_the_format() {
    let mut session = session("IARU Region 1 145 MHz Contest");
    session.log(qso(("G3ABC", "2005", "2M", "CW", "1 IO91WM", "7 IO91WM")));
    let said = write(&session, "2M", "Schöne Grüße").unwrap_err();
    assert!(said.contains('ö'), "{said}");
    assert!(write(&session, "70CM", "").is_err());
    assert!(write(&session, "40M", "").is_err());
    let long = write(&session, "2M", &"word ".repeat(40)).unwrap();
    assert!(long.lines().all(|l| l.trim_end().len() <= 75));
}

#[test]
fn a_millimetre_band_carries_its_factor() {
    let mut session = session("IARU Region 1 UHF and Microwave Contest");
    session.log(qso(("G3ABC", "2005", "6MM", "CW", "1 IO91WM", "7 IO91WM")));
    session.log(qso(("G3ABC", "2006", "3CM", "CW", "1 IO91WM", "8 IO91WM")));
    let text = write(&session, "6MM", "").unwrap();
    assert_eq!(value(&text, "PBand"), "47 GHz");
    assert_eq!(value(&text, "CQSOs"), "1;2");
    assert_eq!((value(&text, "CQSOP"), value(&text, "CToSc")), ("2", "2"));
}
