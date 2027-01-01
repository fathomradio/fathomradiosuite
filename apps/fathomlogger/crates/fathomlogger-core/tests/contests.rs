//! The contests that come with the logbook, each scored with made-up calls
//! by the example or the wording of its sponsor's rules.

use std::collections::BTreeSet;

use fathomlogger_core::{
    builtin_contests, Band, Callsign, Claims, ContestDefinition, ContestSession, EntryClass, Grid,
    Home, Mode, Qso, QtcLine, QtcSeries, UtcDate, UtcTime,
};

fn contest(name: &str) -> ContestDefinition {
    let mut all = builtin_contests().into_iter();
    let found = all.find(|d| d.name.as_deref() == Some(name));
    found.unwrap_or_else(|| panic!("no contest called {name}"))
}

/// Country, continent and DXCC number of the places the tests use.
fn place(name: &str) -> (&'static str, &'static str, u16) {
    match name {
        "US" => ("K", "NA", 291),
        "Canada" => ("VE", "NA", 1),
        "Hawaii" => ("KH6", "OC", 110),
        "Alaska" => ("KL", "NA", 6),
        "Puerto Rico" => ("KP4", "NA", 202),
        "Mexico" => ("XE", "NA", 50),
        "France" => ("F", "EU", 227),
        "Germany" => ("DL", "EU", 230),
        "Japan" => ("JA", "AS", 339),
        "Korea" => ("HL", "AS", 137),
        "England" => ("G", "EU", 223),
        "Spain" => ("EA", "EU", 281),
        "Hungary" => ("HA", "EU", 239),
        "Slovakia" => ("OM", "EU", 504),
        "Czechia" => ("OK", "EU", 503),
        "Croatia" => ("9A", "EU", 497),
        "Serbia" => ("YU", "EU", 296),
        "Poland" => ("SP", "EU", 269),
        "Estonia" => ("ES", "EU", 52),
        "Netherlands" => ("PA", "EU", 263),
        "Romania" => ("YO", "EU", 275),
        "Bulgaria" => ("LZ", "EU", 212),
        "Türkiye" => ("TA", "AS", 390),
        "Kazakhstan" => ("UN", "AS", 130),
        "Asiatic Russia" => ("UA9", "AS", 15),
        "Brazil" => ("PY", "SA", 108),
        "Norway" => ("LA", "EU", 266),
        "Guam" => ("KH2", "OC", 103),
        "Indonesia" => ("YB", "OC", 327),
        "New Zealand" => ("ZL", "OC", 170),
        "Portugal" => ("CT", "EU", 272),
        "South Africa" => ("ZS", "AF", 462),
        "Namibia" => ("V5", "AF", 464),
        "Botswana" => ("A2", "AF", 402),
        "Lesotho" => ("7P", "AF", 432),
        "Belgium" => ("ON", "EU", 209),
        "Denmark" => ("OZ", "EU", 221),
        "Sweden" => ("SM", "EU", 284),
        "Russia" => ("UA", "EU", 54),
        "Australia" => ("VK", "OC", 150),
        "Shetland" => ("GM/s", "EU", 279),
        "Ukraine" => ("UR", "EU", 288),
        "India" => ("VU", "AS", 324),
        "Fernando de Noronha" => ("PY0F", "SA", 56),
        "Scotland" => ("GM", "EU", 279),
        "Aruba" => ("P4", "SA", 91),
        "Finland" => ("OH", "EU", 224),
        "Ireland" => ("EI", "EU", 245),
        "Northern Ireland" => ("GI", "EU", 265),
        "Austria" => ("OE", "EU", 206),
        "Lithuania" => ("LY", "EU", 146),
        "Latvia" => ("YL", "EU", 145),
        "Italy" => ("I", "EU", 248),
        "Sardinia" => ("IS", "EU", 225),
        "Slovenia" => ("S5", "EU", 499),
        "Belarus" => ("EU", "EU", 27),
        "Corsica" => ("TK", "EU", 214),
        "Martinique" => ("FM", "NA", 84),
        "Sicily" => ("IT9", "EU", 248),
        "China" => ("BY", "AS", 318),
        "Hong Kong" => ("VR", "AS", 321),
        "Israel" => ("4X", "AS", 336),
        "Philippines" => ("DU", "OC", 375),
        "Argentina" => ("LU", "SA", 100),
        "Venezuela" => ("YV", "SA", 148),
        "Canary Islands" => ("EA8", "AF", 29),
        other => panic!("{other} is not a place of these tests"),
    }
}

/// One contact: call, place, band, mode, exchange received.
type Contact = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

struct Entry {
    contest: ContestDefinition,
    from: &'static str,
    sent: &'static str,
    call: &'static str,
    station: Option<&'static str>,
    power: Option<&'static str>,
    time: &'static str,
}

impl Entry {
    fn new(name: &str, from: &'static str, sent: &'static str) -> Self {
        Self {
            contest: contest(name),
            from,
            sent,
            call: "N0CALL",
            station: None,
            power: None,
            time: "1944",
        }
    }

    fn session(&self) -> ContestSession {
        let class = EntryClass {
            station: self.station,
            ..EntryClass::default()
        };
        let claims = Claims {
            power: self.power.map(str::to_string),
            ..Claims::default()
        };
        let mut rules = self.contest.rules_claiming(class, &claims);
        let (prefix, continent, _) = place(self.from);
        rules.home = Some(Home {
            call: self.call.into(),
            prefix: prefix.into(),
            continent: continent.into(),
        });
        ContestSession::new(rules)
    }

    /// The same entry for contacts at another time of the day.
    fn at(mut self, time: &'static str) -> Self {
        self.time = time;
        self
    }

    /// The same entry under another call.
    fn signing(mut self, call: &'static str) -> Self {
        self.call = call;
        self
    }

    fn qso(&self, contact: Contact) -> Qso {
        let (call, at, band, mode, received) = contact;
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20270102").unwrap(),
            UtcTime::parse_adif(self.time).unwrap(),
        );
        qso.band = Some(Band::parse(band).unwrap());
        qso.mode = Some(Mode::parse(mode));
        qso.stx = Some(self.sent.into());
        qso.srx = Some(received.into()).filter(|s: &String| !s.is_empty());
        if at != "sea" {
            let (prefix, continent, number) = place(at);
            qso.dxcc = Some(number);
            qso.set_adif_value("APP_FATHOMLOGGER_PREFIX", Some(prefix));
            qso.set_adif_value("CONT", Some(continent));
        }
        qso
    }

    /// Points, multipliers and the total, after checking that each contact
    /// brings what its last field says: points, or why it has none.
    fn scores(&self, contacts: &[(Contact, Result<u32, &str>)]) -> (u64, usize, i64) {
        let mut session = self.session();
        for (contact, expected) in contacts {
            let seen = session.log(self.qso(*contact));
            match expected {
                Ok(points) => {
                    assert_eq!(
                        (seen.points, seen.not_counted, seen.exchange, seen.dupe),
                        (*points, None, None, false),
                        "{contact:?}"
                    );
                }
                Err("dupe") => assert!(seen.dupe, "{contact:?}"),
                Err(why) => {
                    let said = seen.not_counted.or(seen.exchange).unwrap_or_default();
                    assert!(said.contains(why), "{contact:?}: {said}");
                }
            }
        }
        let score = session.score();
        assert_eq!(score.unplaced, 0);
        (score.points, score.multipliers, score.total)
    }
}

#[test]
fn every_file_is_listed_once_and_names_its_rules() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/contests");
    let all = builtin_contests();
    let mut names = BTreeSet::new();
    for definition in &all {
        let name = definition.name.clone().expect("a name");
        assert_eq!(definition.check(), Ok(()), "{name}");
        let rules = definition.rules.clone().expect("which rules it follows");
        assert!(
            rules.contains("202") || rules.contains("version"),
            "{name}: {rules}"
        );
        let report_alone = definition.exchange == ["report"];
        assert_eq!(definition.parts.is_empty(), report_alone, "{name}");
        assert!(!definition.dates.is_empty(), "{name}");
        assert!(names.insert(name), "two contests share a name");
    }
    let mut files = 0;
    for file in std::fs::read_dir(folder).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        let definition: ContestDefinition = serde_json::from_str(&text).unwrap();
        assert!(
            all.contains(&definition),
            "{:?} is not listed",
            definition.id
        );
        files += 1;
    }
    assert_eq!(files, all.len());
}

#[test]
fn sweepstakes_counts_a_station_once_and_sections_once() {
    let entry = Entry::new("ARRL November Sweepstakes, CW", "US", "1 A 65 CT");
    let outside = "only stations in the ARRL and RAC sections";
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "80M", "CW", "12 B 74 STX"), Ok(2)),
            (("K1ABC", "US", "40M", "CW", "15 B 74 STX"), Err("dupe")),
            (("W1AMXY", "US", "40M", "CW", "1 M 09 STX"), Ok(2)),
            (("VE3XYZ", "Canada", "40M", "CW", "7 Q 99 ONE"), Ok(2)),
            (("KP4ABC", "Puerto Rico", "20M", "CW", "4 U 88 PR"), Ok(2)),
            (("F5ABC", "France", "20M", "CW", "4 U 88 DX"), Err(outside)),
            (
                ("N0CALL", "US", "20M", "CW", "4 C 88 KS"),
                Err("precedence")
            ),
            (("N0CALL", "US", "20M", "SSB", "4 A 88 KS"), Err("SSB")),
        ]),
        // The unread exchange still has a contact and a section.
        (10, 4, 40)
    );
}

#[test]
fn top_band_contests() {
    let arrl = Entry::new("ARRL 160-Meter Contest", "US", "CT");
    assert_eq!(
        arrl.scores(&[
            (("K1ABC", "US", "160M", "CW", "EMA"), Ok(2)),
            (("KH6ABC", "Hawaii", "160M", "CW", "PAC"), Ok(2)),
            (("VE3XYZ", "Canada", "160M", "CW", "ONE"), Ok(2)),
            (("F5ABC", "France", "160M", "CW", ""), Ok(5)),
            (("F5ABD", "France", "160M", "CW", ""), Ok(5)),
            (("DL5ABC", "Germany", "80M", "CW", ""), Err("80m")),
        ]),
        (16, 4, 64)
    );
    let dx = Entry::new("ARRL 160-Meter Contest", "France", "DX");
    assert_eq!(
        dx.scores(&[
            (("K1ABC", "US", "160M", "CW", "EMA"), Ok(5)),
            (
                ("DL5ABC", "Germany", "160M", "CW", ""),
                Err("DX stations work only")
            ),
        ]),
        (5, 1, 5)
    );
    let cq = Entry::new("CQ World Wide 160-Meter Contest, SSB", "US", "CT");
    assert_eq!(
        cq.scores(&[
            (("K1ABC", "US", "160M", "SSB", "MA"), Ok(2)),
            (("VE2XYZ", "Canada", "160M", "SSB", "QC"), Ok(5)),
            (("VE2XYY", "Canada", "160M", "SSB", "VE2"), Ok(5)),
            (("KH6ABC", "Hawaii", "160M", "SSB", "HI"), Ok(10)),
            (("F5ABC", "France", "160M", "SSB", "14"), Ok(10)),
            (("F5ABC/MM", "sea", "160M", "SSB", "14"), Ok(5)),
        ]),
        // MA, VE2, Hawaii and France.
        (37, 4, 148)
    );
    let mut stew = Entry::new("Stew Perry Topband Distance Challenge", "US", "FN31");
    let contacts = [
        (("K1ABC", "US", "160M", "CW", "FN42"), Ok(1)),
        // FN31 to EM12 is 2200 km between the middles.
        (("K5ABC", "US", "160M", "CW", "EM12"), Ok(5)),
        (("F5ABC", "France", "160M", "CW", "JN18"), Ok(12)),
        (
            ("F5ABD", "France", "160M", "CW", "ZN18"),
            Err("both grid squares"),
        ),
    ];
    assert_eq!(stew.scores(&contacts[..3]), (18, 0, 18));
    stew.power = Some("More than 5 and up to 100 watts");
    assert_eq!(stew.scores(&contacts[..3]), (18, 0, 27));
    let seen = stew.session().log(stew.qso(contacts[3].0));
    assert_eq!(
        (seen.points, seen.not_counted.as_deref()),
        (0, Some("no points yet: needs both grid squares"))
    );
}

#[test]
fn ten_meters_counts_each_mode_by_itself() {
    let entry = Entry::new("ARRL 10-Meter Contest", "US", "CT");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "10M", "CW", "MA"), Ok(4)),
            (("K1ABC", "US", "10M", "SSB", "MA"), Ok(2)),
            (("K1ABC", "US", "10M", "FM", "MA"), Err("dupe")),
            (("KH6ABC", "Hawaii", "10M", "CW", "HI"), Ok(4)),
            (("VO1ABC", "Canada", "10M", "CW", "NL"), Ok(4)),
            (("VO1ABD", "Canada", "10M", "CW", "NF"), Ok(4)),
            (("XE1ABC", "Mexico", "10M", "CW", "CMX"), Ok(4)),
            (("F5ABC", "France", "10M", "CW", "014"), Ok(4)),
            (("F5ABC/MM", "sea", "10M", "CW", "2"), Ok(4)),
            (("DL5ABC", "Germany", "10M", "FT8", "014"), Err("FT8")),
        ]),
        // MA twice, HI, NF, CMX, France and region 2.
        (30, 7, 210)
    );
}

#[test]
fn the_dx_contest_is_between_the_two_sides() {
    let home = Entry::new("ARRL International DX Contest, CW", "US", "CT");
    assert_eq!(
        home.scores(&[
            (("F5ABC", "France", "20M", "CW", "100"), Ok(3)),
            (("F5ABC", "France", "15M", "CW", "KW"), Ok(3)),
            (("KH6ABC", "Hawaii", "20M", "CW", "5W"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "MA"), Err("only DX")),
            (("VE3XYZ", "Canada", "20M", "CW", "ON"), Err("only DX")),
        ]),
        (9, 3, 27)
    );
    let abroad = Entry::new("ARRL International DX Contest, Phone", "Alaska", "100");
    assert_eq!(
        abroad.scores(&[
            (("K1ABC", "US", "20M", "SSB", "MA"), Ok(3)),
            (("K1ABC", "US", "15M", "SSB", "MA"), Ok(3)),
            (("VO2ABC", "Canada", "15M", "SSB", "LB"), Ok(3)),
            (("F5ABC", "France", "20M", "SSB", "100"), Err("only W/VE")),
        ]),
        (9, 3, 27)
    );
}

#[test]
fn rtty_contests() {
    let roundup = Entry::new("ARRL RTTY Roundup", "US", "CT");
    assert_eq!(
        roundup.scores(&[
            (("K1ABC", "US", "20M", "RTTY", "MA"), Ok(1)),
            (("K1ABC", "US", "15M", "RTTY", "MA"), Ok(1)),
            (("KL7ABC", "Alaska", "15M", "RTTY", "0012"), Ok(1)),
            (("VE3XYZ", "Canada", "15M", "RTTY", "ON"), Ok(1)),
            (("F5ABC", "France", "15M", "RTTY", "12"), Ok(1)),
            (("F5ABD", "France", "15M", "FT8", "12"), Err("FT8")),
            (("F5ABD", "France", "160M", "RTTY", "12"), Err("160m")),
        ]),
        (5, 4, 20)
    );
    let world = Entry::new("CQ World Wide DX Contest, RTTY", "US", "5 CT");
    assert_eq!(
        world.scores(&[
            (("K1ABC", "US", "20M", "RTTY", "05 MA"), Ok(1)),
            (("VE8ABC", "Canada", "20M", "RTTY", "1 NT"), Ok(2)),
            (("KH6ABC", "Hawaii", "20M", "RTTY", "31"), Ok(3)),
            (("F5ABC", "France", "20M", "RTTY", "14 DX"), Ok(3)),
            (("F5ABC", "France", "15M", "RTTY", "14"), Ok(3)),
        ]),
        // Zones 5, 1, 31, 14 and 14; five countries; MA and NWT.
        (12, 12, 144)
    );
    let written = world.contest.for_cabrillo(&[
        world.qso(("F5ABC", "France", "20M", "RTTY", "14")),
        world.qso(("K1ABC", "US", "20M", "RTTY", "05 MA")),
    ]);
    assert_eq!(written[0].srx.as_deref(), Some("14 DX"));
    assert_eq!(written[1].srx.as_deref(), Some("05 MA"));

    let prefixes = Entry::new("CQ WPX RTTY Contest", "US", "001");
    assert_eq!(
        prefixes.scores(&[
            (("K1ABC", "US", "20M", "RTTY", "001"), Ok(1)),
            (("K1ABC", "US", "80M", "RTTY", "002"), Ok(2)),
            (("VE3XYZ", "Canada", "20M", "RTTY", "9"), Ok(2)),
            (("VE3XYZ", "Canada", "40M", "RTTY", "10"), Ok(4)),
            (("F5ABC", "France", "20M", "RTTY", "9"), Ok(3)),
            (("F5ABC", "France", "40M", "RTTY", "9"), Ok(6)),
        ]),
        (18, 3, 54)
    );
}

#[test]
fn grid_contests_on_ft8() {
    let arrl = Entry::new("ARRL International Digital Contest", "US", "FN31");
    assert_eq!(
        arrl.scores(&[
            (("K1ABC", "US", "20M", "FT8", "FN42"), Ok(2)),
            (("K5ABC", "US", "20M", "FT8", "EM12"), Ok(6)),
            (("K5ABC", "US", "6M", "FT8", "EM12"), Ok(6)),
            (("K1ABD", "US", "20M", "RTTY", "FN42"), Err("RTTY")),
        ]),
        (14, 0, 14)
    );
    for name in ["World Wide Digi DX Contest", "FT Challenge"] {
        let entry = Entry::new(name, "US", "FN31");
        assert_eq!(
            entry.scores(&[
                (("K1ABC", "US", "20M", "FT8", "FN42"), Ok(1)),
                (("F5ABC", "France", "20M", "FT8", "JN18"), Ok(2)),
                (("F5ABD", "France", "20M", "FT8", "JN23"), Ok(3)),
                (("F5ABD", "France", "15M", "FT8", "JN23"), Ok(3)),
                (("JA1ABC", "Japan", "15M", "PSK31", "PM95"), Err("PSK")),
            ]),
            (9, 3, 27),
            "{name}"
        );
    }
    let unsaid = Entry::new("FT Challenge", "US", "FN31");
    assert_eq!(
        unsaid.scores(&[(("K1ABC", "US", "20M", "FT8", "ZZ00"), Ok(1))]),
        (1, 0, 0)
    );
}

#[test]
fn vhf_contests_count_squares_and_rovers() {
    let fixed = Entry::new("ARRL January VHF Contest", "US", "FN31");
    let contacts = [
        (("K1ABC", "US", "2M", "SSB", "FN42"), Ok(1)),
        (("K1ABC", "US", "70CM", "CW", "FN42"), Ok(2)),
        (("K1ABC", "US", "23CM", "CW", "FN42"), Ok(4)),
        (("K1ABC", "US", "3CM", "CW", "FN42"), Ok(8)),
        (("N0CALL/R", "US", "2M", "SSB", "FN31"), Ok(1)),
        (("N0CALL/R", "US", "2M", "SSB", "FN32"), Ok(1)),
        (("N0CALL/R", "US", "2M", "FT8", "FN32"), Err("dupe")),
    ];
    assert_eq!(fixed.scores(&contacts), (17, 6, 102));
    let mut rover = Entry::new("ARRL January VHF Contest", "US", "FN31");
    rover.station = Some("ROVER");
    assert_eq!(rover.scores(&contacts), (17, 7, 119));
    let june = Entry::new("ARRL June VHF Contest", "France", "JN18");
    assert_eq!(
        june.scores(&[
            (("K1ABC", "US", "13CM", "CW", "FN42"), Ok(4)),
            (("K1ABC", "US", "33CM", "CW", "FN42"), Ok(3)),
            (("DL5ABC", "Germany", "2M", "CW", "JN58"), Err("only W/VE")),
        ]),
        (7, 2, 14)
    );
    let cq = Entry::new("CQ World Wide VHF Contest, SSB, CW and FM", "US", "FN31");
    assert_eq!(cq.contest.cabrillo_name(), "CQ-VHF-SSBCW");
    assert_eq!(
        cq.scores(&[
            (("K1ABC", "US", "6M", "SSB", "FN42"), Ok(1)),
            (("K1ABC", "US", "2M", "FM", "FN42"), Ok(2)),
            (("K1ABC", "US", "2M", "FT8", "FN42"), Err("FT8")),
        ]),
        (3, 2, 6)
    );
    let mut session = cq.session();
    for own in ["FN31", "FN32"] {
        let mut qso = cq.qso(("K1ABC", "US", "2M", "SSB", "FN42"));
        qso.set_adif_value("MY_GRIDSQUARE", Some(own));
        assert!(!session.log(qso).dupe);
    }
    // A rover's contacts and squares are new in each square it visits.
    assert_eq!((session.score().multipliers, session.score().total), (2, 8));
}

#[test]
fn the_222_contest_scores_its_own_example_log() {
    let entry = Entry::new("ARRL 222 MHz and Up Distance Contest", "US", "EN44XA");
    assert_eq!(
        entry.scores(&[
            (("K9ABC/R", "US", "23CM", "CW", "EN44BC"), Ok(294)),
            (("W9ABC/R", "US", "3CM", "CW", "EN43XX"), Ok(30)),
            (("K8ABC/R", "US", "70CM", "CW", "EN74DE"), Ok(346)),
            (("K8ABC/R", "US", "70CM", "CW", "EN73AA"), Ok(347)),
            (("K8ABC/R", "US", "33CM", "CW", "EN73AA"), Ok(1388)),
            (("W9AMXY/R", "US", "23CM", "CW", "EN44XA"), Ok(2)),
        ]),
        (2407, 0, 2407)
    );
}

#[test]
fn moonbounce_and_the_iaru_championship() {
    let moon = Entry::new("ARRL EME Contest", "US", "FN31");
    assert_eq!(
        moon.scores(&[
            (("F5ABC", "France", "2M", "JT65", "JN18"), Ok(100)),
            (("F5ABC", "France", "2M", "CW", "JN18"), Err("dupe")),
            (("F5ABC", "France", "23CM", "CW", "JN18"), Ok(100)),
        ]),
        (200, 2, 400)
    );
    let iaru = Entry::new("IARU HF World Championship", "US", "08");
    assert_eq!(
        iaru.scores(&[
            (("K1ABC", "US", "20M", "CW", "8"), Ok(1)),
            (("K1ABC", "US", "20M", "SSB", "8"), Ok(1)),
            (("K5ABC", "US", "20M", "CW", "7"), Ok(3)),
            (("F5ABC", "France", "20M", "CW", "27"), Ok(5)),
            (("DL0ABC", "Germany", "20M", "CW", "DARC"), Ok(1)),
            (("DL5ABC", "Germany", "20M", "CW", "R1"), Ok(1)),
            (("DL5ABC", "Germany", "40M", "CW", "R1"), Ok(1)),
            (
                ("DL5ABD", "Germany", "40M", "CW", "91"),
                Err("ITU zone or society")
            ),
        ]),
        // Zones 8, 7 and 27, DARC, R1 and R1 again on 40 m. The unread zone
        // has points and no multiplier.
        (18, 6, 108)
    );
}

#[test]
fn contests_for_new_operators_and_schools() {
    let rookie = Entry::new("ARRL Rookie Roundup, CW", "US", "AVERY 27 CT");
    assert_eq!(
        rookie.scores(&[
            (("K1ABC", "US", "20M", "CW", "SAM 25 MA"), Ok(2)),
            (("K1ABC", "US", "40M", "CW", "SAM 25 MA"), Ok(2)),
            (("XE1ABC", "Mexico", "20M", "CW", "RAMON 96 XE1"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "LEE 75 DX"), Ok(1)),
        ]),
        (6, 3, 18)
    );
    let helper = Entry::new("ARRL Rookie Roundup, Phone", "US", "LEE 74 CT");
    assert_eq!(
        helper.scores(&[
            (("K1ABC", "US", "20M", "SSB", "SAM 24 MA"), Ok(1)),
            (("K1ABD", "US", "20M", "SSB", "KIM 23 MA"), Err("rookie")),
        ]),
        (1, 1, 1)
    );
    let school = Entry::new("ARRL School Club Roundup", "US", "S CT");
    assert_eq!(
        school.scores(&[
            (("K1ABC", "US", "20M", "SSB", "C MA"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "C MA"), Ok(2)),
            (("K1ABC", "US", "20M", "RTTY", "C MA"), Ok(2)),
            (("N0CALL", "US", "2M", "FM", "S KS"), Ok(1)),
            (("F5ABC", "France", "20M", "SSB", "I DX"), Ok(1)),
            (("F5ABD", "France", "17M", "SSB", "I DX"), Err("17m")),
        ]),
        // MA, KS and France, one club at 2 and one school at 5.
        (7, 10, 70)
    );
}

#[test]
fn the_sprints_need_one_station_in_north_america() {
    let home = Entry::new("North American Sprint, RTTY", "US", "1 AVERY CT");
    assert_eq!(
        home.scores(&[
            (("K1ABC", "US", "20M", "RTTY", "12 SAM MA"), Ok(1)),
            (("K1ABC", "US", "40M", "RTTY", "13 SAM MA"), Ok(1)),
            (("KH6ABC", "Hawaii", "20M", "RTTY", "4 LEE HI"), Ok(1)),
            (("F5ABC", "France", "20M", "RTTY", "4 KIM DX"), Ok(1)),
        ]),
        (4, 2, 8)
    );
    let abroad = Entry::new("North American Sprint, SSB", "France", "1 KIM DX");
    let rules = "one of the two stations";
    assert_eq!(
        abroad.scores(&[
            (("K1ABC", "US", "20M", "SSB", "12 SAM MA"), Ok(1)),
            (("KH6ABC", "Hawaii", "20M", "SSB", "4 LEE HI"), Ok(1)),
            (("DL5ABC", "Germany", "20M", "SSB", "4 LEE DX"), Err(rules)),
        ]),
        (2, 2, 4)
    );
}

/// Every contest where stations of one area work the rest: those with a list
/// of counties.
fn qso_parties() -> Vec<ContestDefinition> {
    let mut all = builtin_contests();
    all.retain(|d| d.lists.contains_key("counties"));
    all
}

#[test]
fn every_qso_party_needs_a_station_of_its_area_and_counts_each_county() {
    let parties = qso_parties();
    assert_eq!(parties.len(), 47);
    for contest in parties {
        let name = contest.name.clone().unwrap();
        let counties = contest.lists["counties"].clone();
        let (first, second) = (counties[0].as_str(), counties[1].as_str());
        let before = match (contest.parts[0].kind, contest.parts.len()) {
            (_, 1) => "",
            (fathomlogger_core::PartKind::Serial, _) => "7 ",
            _ => "BEN ",
        };
        let sent = |place: &str| -> &'static str { format!("{before}{place}").leak() };
        let band = if contest.bands.iter().any(|b| b == "20M") {
            "20M"
        } else {
            panic!("{name} has no 20 m")
        };
        let entry = |from: &str| Entry {
            contest: contest.clone(),
            from: "US",
            sent: sent(from),
            call: "N0CALL",
            station: None,
            power: None,
            time: "1944",
        };
        let got = |place: &str| ("K1ABC", "US", band, "SSB", sent(place));
        let points = |entry: &Entry, contact| entry.session().check(&entry.qso(contact)).points;

        // From outside: only the area counts, and the same call counts
        // again from another county.
        let away = entry("CT");
        let one = points(&away, got(first));
        assert!(one > 0, "{name}");
        let (_, multipliers, _) = away.scores(&[
            (got(first), Ok(one)),
            (got(first), Err("dupe")),
            (("K1ABC", "US", band, "SSB", ""), Err("dupe")),
            (got(second), Ok(one)),
            (
                ("K1ABD", "US", band, "SSB", sent("MA")),
                Err("one of the two stations must be in"),
            ),
        ]);
        assert_eq!(multipliers, 2, "{name}");

        // From inside, everyone counts, and a rover may work a station again
        // from its next county.
        let home = entry(first);
        let one = points(&home, got("CT"));
        assert!(one > 0, "{name}");
        let mut session = home.session();
        assert!(session.log(home.qso(got("CT"))).new_multiplier, "{name}");
        let mut moved = home.qso(got("CT"));
        assert!(session.check(&moved).dupe, "{name}");
        moved.stx = Some(sent(second).into());
        assert!(!session.check(&moved).dupe, "{name}");
        assert_eq!(session.log(moved).points, one, "{name}");
        assert_eq!(session.score().multipliers, 1, "{name}");
    }
}

#[test]
fn a_county_can_count_as_its_state_and_power_multiplies() {
    let mut florida = Entry::new("Florida QSO Party", "US", "ALC");
    florida.power = Some("More than 5 and less than 100 watts");
    assert_eq!(
        florida.scores(&[
            (("K1ABC", "US", "20M", "CW", "CT"), Ok(2)),
            (("K4ABC", "US", "20M", "CW", "DAD"), Ok(2)),
            (("K4ABD", "US", "40M", "CW", "BRO"), Ok(2)),
            (("DL5ABC", "Germany", "20M", "SSB", "DL"), Ok(1)),
            (("K1ABC", "US", "20M", "SSB", "CT"), Ok(1)),
            (("F5ABC/MM", "sea", "15M", "CW", "R1"), Ok(2)),
            (("K1ABC", "US", "80M", "CW", "CT"), Err("80m")),
            (("K1ABC", "US", "20M", "RTTY", "CT"), Err("RTTY")),
            (("K1ABC", "US", "10M", "CW", "XX"), Err("county")),
        ]),
        // CT, Florida once and region 1 in CW, Germany and CT on phone. The
        // unread exchange has points and no multiplier.
        (12, 5, 120)
    );
    let mut wisconsin = Entry::new("Wisconsin QSO Party", "US", "CT");
    wisconsin.power = Some("5 to 100 watts");
    assert_eq!(
        wisconsin.scores(&[
            (("W9FK", "US", "20M", "CW", "MIL"), Ok(2)),
            (("W9FK", "US", "20M", "SSB", "MIL"), Ok(1)),
            (("W9FK", "US", "6M", "SSB", "MIL"), Ok(1)),
            (("K9ABC", "US", "20M", "FT8", "DAN"), Err("FT8")),
            (("K9ABC", "US", "20M", "RTTY", "DAN"), Ok(2)),
        ]),
        // 6 points, 2 counties and 1.5 for the power; W9FK on 20 m twice.
        (6, 2, 18 + 200)
    );
}

#[test]
fn multipliers_stop_at_the_most_a_party_counts() {
    let salmon = Entry::new("Washington State Salmon Run", "US", "KING");
    let mut session = salmon.session();
    for number in 1..=12u16 {
        let mut qso = salmon.qso(("F5ABC", "France", "20M", "CW", "F"));
        qso.call = Callsign::parse(&format!("F5AB{}", char::from(b'A' + number as u8))).unwrap();
        qso.dxcc = Some(300 + number);
        assert_eq!(session.log(qso).new_multiplier, number <= 10, "{number}");
    }
    // A state still counts, and so does DC, as Maryland.
    session.log(salmon.qso(("K3ABC", "US", "20M", "CW", "DC")));
    session.log(salmon.qso(("K3ABD", "US", "20M", "SSB", "MD")));
    session.log(salmon.qso(("W7DX", "US", "20M", "SSB", "SNO")));
    session.log(salmon.qso(("W7DX", "US", "40M", "SSB", "SNO")));
    session.log(salmon.qso(("W7DX", "US", "40M", "CW", "SNO")));
    let score = session.score();
    // 13 in CW and 1 on phone, then W7DX three times.
    assert_eq!((score.points, score.multipliers), (13 * 3 + 2 + 7, 12));
    assert_eq!((score.bonus, score.total), (1000, 48 * 12 + 1000));
    let by_band: usize = session.by_band().iter().map(|b| b.multipliers).sum();
    assert_eq!(by_band, 12);
    // A live scoreboard has the same by band and kind of mode.
    let board = session.board();
    let rows: Vec<_> = board.iter().map(|r| (r.band, r.mode, r.qsos)).collect();
    assert_eq!(rows.iter().map(|r| r.2).sum::<usize>(), score.qsos);
    assert!(rows.contains(&("40M", "PH", 1)) && rows.contains(&("40M", "CW", 1)));
    let brought = board.iter().flat_map(|r| r.multipliers.values());
    assert_eq!(brought.sum::<usize>(), 12);
    assert_eq!(board.iter().map(|r| r.points).sum::<u64>(), score.points);

    let california = Entry::new("California QSO Party", "US", "7 ALAM");
    let mut session = california.session();
    let provinces = ["AB", "BC", "MB", "NB", "NL", "NS", "NT", "NU", "ON", "PE"];
    let states = "AL AK AZ AR CO CT DE FL GA HI ID IL IN IA KS KY LA ME MD MA MI MN MS MO MT NE \
                  NV NH NJ NM NY NC ND OH OK OR PA RI SC SD TN TX UT VT VA WA WV WI WY";
    for (i, place) in states.split_whitespace().chain(provinces).enumerate() {
        let mut qso = california.qso(("K1ABC", "US", "20M", "CW", ""));
        qso.call = Callsign::parse(&format!("K1A{}A", char::from(b'A' + (i % 26) as u8))).unwrap();
        qso.srx = Some(format!("{i} {place}"));
        qso.band = Some(Band::parse(["20M", "40M", "80M"][i / 26]).unwrap());
        assert_eq!(session.log(qso).new_multiplier, i < 58, "{place}");
    }
    assert_eq!(session.score().multipliers, 58);
}

#[test]
fn parties_with_rules_of_their_own() {
    // CW and digital are one mode in Louisiana, and three in New York.
    let louisiana = Entry::new("Louisiana QSO Party", "US", "CT");
    assert_eq!(
        louisiana.scores(&[
            (("N5LCC", "US", "20M", "CW", "ORLE"), Ok(4)),
            (("N5LCC", "US", "20M", "RTTY", "ORLE"), Err("dupe")),
            (("N5LCC", "US", "20M", "SSB", "ORLE"), Ok(2)),
        ]),
        (6, 2, 12 + 100)
    );
    let york = Entry::new("New York QSO Party", "US", "ALB");
    assert_eq!(
        york.scores(&[
            (("K2ABC", "US", "20M", "CW", "ERI"), Ok(2)),
            (("K2ABC", "US", "20M", "RTTY", "ERI"), Ok(3)),
            (("K2ABC", "US", "20M", "FT8", "ERI"), Err("dupe")),
            (("K2ABD", "US", "20M", "SSB", "NAS"), Ok(1)),
            (("F5ABC", "France", "20M", "SSB", "DX"), Ok(1)),
        ]),
        // Two counties, and New York once.
        (7, 3, 21)
    );
    // Contacts between two stations of South Carolina are worth less.
    let carolina = Entry::new("South Carolina QSO Party", "US", "AIKE");
    assert_eq!(
        carolina.scores(&[
            (("K1ABC", "US", "20M", "CW", "CT"), Ok(4)),
            (("WW4SF/M", "US", "20M", "CW", "CHAR"), Ok(2)),
            (("WW4SF/M", "US", "20M", "CW", "GVIL"), Ok(2)),
        ]),
        // CT, two counties and South Carolina; the bonus once on a band.
        (8, 4, 32 + 250)
    );
    let ontario = Entry::new("Ontario QSO Party", "US", "CT");
    assert_eq!(
        ontario.scores(&[
            (("VE3CCO", "Canada", "20M", "CW", "TOR"), Ok(10)),
            (("VE3XYZ", "Canada", "40M", "CW", "TOR"), Ok(2)),
        ]),
        (12, 2, 24)
    );
    let ohio = Entry::new("Ohio QSO Party", "US", "ADAM");
    assert_eq!(
        ohio.scores(&[
            (("VY1ABC", "Canada", "20M", "CW", "YT"), Ok(2)),
            (("VY0ABC", "Canada", "20M", "CW", "NU"), Ok(2)),
            (("F5ABC", "France", "20M", "CW", "DX"), Ok(2)),
            (("DL5ABC", "Germany", "20M", "CW", "DX"), Ok(2)),
            (("K1ABC/M", "US", "20M", "SSB", "CT"), Ok(1)),
            (("K1ABC/M", "US", "20M", "SSB", "MA"), Ok(1)),
        ]),
        (10, 4, 40)
    );
    let atlantic = Entry::new("Atlantic Canada QSO Party", "Canada", "NSHRM");
    assert_eq!(
        atlantic.scores(&[
            (("VE1RAC", "Canada", "20M", "CW", "NSKGS"), Ok(1)),
            (("VY2ABC", "Canada", "20M", "CW", "PEPRN"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "CT"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "CT"), Ok(1)),
        ]),
        (4, 4, 16 + 5)
    );
    let england = Entry::new("New England QSO Party", "US", "MAMID");
    assert_eq!(
        england.scores(&[
            (("K1ABC", "US", "20M", "CW", "MAWOR"), Ok(2)),
            (("K1ABD", "US", "20M", "CW", "MABER"), Ok(2)),
            (("VO2ABC", "Canada", "20M", "SSB", "VO2"), Ok(1)),
            (("VO1ABC", "Canada", "20M", "SSB", "VO1"), Ok(1)),
        ]),
        (6, 3, 18)
    );
}

#[test]
fn a_name_that_reads_as_a_county_is_still_a_name() {
    // BEN is also Benton County.
    let minnesota = Entry::new("Minnesota QSO Party", "US", "TOM CT");
    assert_eq!(
        minnesota.scores(&[
            (("K1ABC", "US", "20M", "CW", "BEN MA"), Err("Minnesota")),
            (("K0ABC", "US", "20M", "CW", "BEN DAK"), Ok(3)),
            (("K0ABC", "US", "20M", "CW", "BEN"), Err("dupe")),
        ]),
        (3, 1, 3)
    );
    // An entrant called Ben is not in Minnesota for that.
    let ben = Entry::new("Minnesota QSO Party", "US", "BEN CT");
    let qso = ben.qso(("K1ABC", "US", "20M", "CW", "TOM MA"));
    assert!(ben.session().check(&qso).not_counted.is_some());
}

#[test]
fn a_contest_in_two_periods_rests_between_them() {
    let texas = Entry::new("Texas QSO Party", "US", "HARR");
    let mut qso = texas.qso(("K1ABC", "US", "20M", "CW", "CT"));
    let mut at = |date: &str, time: &str| {
        qso.qso_date = UtcDate::parse_adif(date).unwrap();
        qso.time_on = UtcTime::parse_adif(time).unwrap();
        texas.session().check(&qso)
    };
    // 19 and 20 September 2026 are a Saturday and a Sunday.
    assert_eq!(at("20260919", "0300").points, 3);
    assert_eq!(at("20260920", "0159").points, 3);
    let pause = at("20260920", "0200");
    assert_eq!(pause.points, 0);
    assert_eq!(
        pause.not_counted.as_deref(),
        Some("the contest pauses from 0200 to 1400 UTC")
    );
    assert_eq!(at("20260920", "1400").points, 3);
}

#[test]
fn rac_contests_pay_for_canada_and_its_own_stations() {
    let entry = Entry::new("RAC Canada Winter Contest", "US", "1");
    assert_eq!(
        entry.scores(&[
            (("VE3RHQ", "Canada", "20M", "CW", "ON"), Ok(20)),
            (("VE3XYZ", "Canada", "20M", "SSB", "ON"), Ok(10)),
            (("VE7XYZ", "Canada", "20M", "SSB", "BC"), Ok(10)),
            (("VE0ABC", "Canada", "20M", "SSB", "12"), Ok(10)),
            (("K1ABC", "US", "20M", "SSB", "34"), Ok(2)),
        ]),
        (52, 3, 156)
    );
    // Without a Canadian contact the entry still has one multiplier.
    let abroad = [(("K1ABC", "US", "20M", "SSB", "34"), Ok(2))];
    assert_eq!(entry.scores(&abroad), (2, 1, 2));
}

#[test]
fn a_definition_with_a_rule_that_cannot_work_is_refused() {
    let refused = |change: &str| {
        let text = format!(r#"{{ "id": "X", {change} }}"#);
        match serde_json::from_str::<ContestDefinition>(&text) {
            Ok(definition) => definition.check().unwrap_err(),
            Err(e) => e.to_string(),
        }
    };
    let pause = |from: &str, until: &str| {
        refused(&format!(
            r#""pauses": [{{ "day": "sunday", "hours": {{ "from": "{from}", "until": "{until}" }} }}]"#
        ))
    };
    assert!(pause("1200", "0200").contains("not hours of a day"));
    assert!(pause("0260", "1200").contains("not hours of a day"));
    assert!(pause("0200", "2430").contains("not hours of a day"));
    assert!(refused(r#""everyPlace": true"#).contains("theirPlace"));
    assert!(refused(r#""againAfterPause": true"#).contains("needs pauses"));
    let bonus = r#""bonusStations": [{ "calls": [], "points": 5 }]"#;
    assert!(refused(bonus).contains("needs calls"));
    let both = r#""bonusStations": [{ "calls": ["K1ABC"], "received": ["number"], "points": 5 }]"#;
    assert!(refused(both).contains("needs calls"));
    let unknown = r#""bonusStations": [{ "received": ["knights"], "points": 5 }]"#;
    assert!(refused(unknown).contains("no list called knights"));
    let pairs = r#""multipliers": [{ "kind": "grid", "pairs": true }]"#;
    assert!(refused(pairs).contains("pairs is for"));
    assert!(refused(r#""slotStart": "0100""#).contains("slotStart"));
    let both = r#""bandSums": true, "sums": [{ "modes": ["CW"] }]"#;
    assert!(refused(both).contains("do not go together"));
    let group = r#""multipliers": [{ "kind": "grid", "group": 3, "factor": true }]"#;
    assert!(refused(group).contains("group is for"));
    let up = r#""multipliers": [{ "kind": "grid", "roundUp": true }]"#;
    assert!(refused(up).contains("group is for"));
    let points = r#""bonuses": [{ "name": "A", "value": 1, "points": 5 }]"#;
    assert!(refused(points).contains("for a power"));
    let letter = r#""multipliers": [{ "kind": "dxcc", "firstLetter": true }]"#;
    assert!(refused(letter).contains("firstLetter"));
    let hours = r#""scoring": [{ "when": { "hours": [{ "from": "5", "until": "6" }] } }]"#;
    assert!(refused(hours).contains("not hours of a day"));
    let date = |rest: &str| refused(&format!(r#""dates": [{{ "start": "1300", {rest} }}]"#));
    assert!(date(r#""weekday": "monday""#).contains("dates need hours"));
    assert!(date(r#""weekday": "monday", "week": 5, "hours": 1"#).contains("dates need"));
    assert!(date(r#""weekday": "monday", "month": 3, "hours": 1"#).contains("dates need"));
    assert!(date(r#""weekday": "monday", "months": [13], "hours": 1"#).contains("dates need"));
    assert!(date(r#""month": 3, "day": 1, "week": 1, "hours": 1"#).contains("dates need"));
}

#[test]
fn weekly_cw_tests_count_each_station_as_a_multiplier() {
    let ops = Entry::new("CWops Test (CWT)", "US", "PAT 9999");
    assert_eq!(
        ops.scores(&[
            (("K1ABC", "US", "20M", "CW", "SAM 1234"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "SAM 1234"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "SAM 1234"), Err("dupe")),
            (("F5ABC", "France", "20M", "CW", "LOU F"), Ok(1)),
            (("K1ABD", "US", "30M", "CW", "KIM CT"), Err("band")),
        ]),
        (3, 2, 6)
    );
    let open = Entry::new("CWops CW Open", "US", "1 PAT");
    assert_eq!(
        open.scores(&[
            (("K1ABC", "US", "20M", "CW", "12 SAM"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "40 SAM"), Ok(1)),
        ]),
        (2, 1, 2)
    );
    let mst = Entry::new("ICWC Medium Speed Test (MST)", "US", "PAT 1");
    assert_eq!(
        mst.scores(&[(("K1ABC", "US", "20M", "CW", "SAM 12"), Ok(1))]),
        (1, 1, 1)
    );
    let sprint = Entry::new("NCCC Sprint (NS), CW", "US", "1 PAT CT");
    assert_eq!(
        sprint.scores(&[
            (("K1ABC", "US", "20M", "CW", "3 SAM MA"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "9 SAM MA"), Ok(1)),
            (("K1ABD", "US", "40M", "CW", "9 KIM DC"), Ok(1)),
            (("P4ABC", "Aruba", "40M", "CW", "9 LOU DX"), Ok(1)),
            (("F5ABC", "France", "40M", "CW", "4 LOU DX"), Ok(1)),
        ]),
        (5, 4, 20)
    );
    let digital = Entry::new("NCCC Sprint (NS), FT4", "US", "FN31");
    assert_eq!(
        digital.scores(&[
            (("K1ABC", "US", "20M", "FT4", "FN42"), Ok(1)),
            (("K1ABC", "US", "40M", "FT4", "FN42"), Ok(1)),
            (("K1ABD", "US", "40M", "FT8", "FN42"), Err("does not count")),
        ]),
        (2, 2, 4)
    );
}

#[test]
fn a_sideband_contest_pays_by_the_group_the_operator_sends() {
    let entry = Entry::new("Worldwide Sideband Activity Contest", "US", "OM");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "20M", "SSB", "OM"), Ok(1)),
            (("K1ABD", "US", "20M", "SSB", "YL"), Ok(5)),
            (("F5ABC", "France", "20M", "SSB", "Y"), Ok(10)),
            (("F5ABC", "France", "40M", "SSB", "YYL"), Ok(15)),
        ]),
        (31, 2, 62)
    );
}

#[test]
fn straight_key_sprints_pay_once_for_a_members_level() {
    let entry = Entry::new("SKCC Weekend Sprintathon (WES)", "US", "CT PAT 9999T");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "20M", "CW", "MA SAM 1234C"), Ok(1)),
            // The level counts once in the event, and the state too.
            (("K1ABC", "US", "40M", "CW", "MA SAM 1234C"), Ok(1)),
            (("K1ABD", "US", "40M", "CW", "MA KIM 88T"), Ok(1)),
            (("F5ABC", "France", "40M", "CW", "F LOU 7S"), Ok(1)),
            (("K1ABE", "US", "40M", "CW", "RI ALEX NONE"), Ok(1)),
            (("KS1KCC", "US", "20M", "CW", "RI ROBIN 1"), Ok(1)),
            (("KS1KCC", "US", "40M", "CW", "RI ROBIN 1"), Ok(1)),
        ]),
        (7, 3, 21 + 5 + 10 + 15 + 50)
    );
    let mut naqcc = Entry::new("NAQCC Sprint", "US", "CT 9999");
    let contacts = [
        (("K1ABC", "US", "20M", "CW", "MA 1234"), Ok(2)),
        (("K1ABD", "US", "20M", "CW", "RI 5W"), Ok(1)),
    ];
    assert_eq!(naqcc.scores(&contacts), (3, 2, 6));
    naqcc.power = Some("Bug for every character");
    assert_eq!(naqcc.scores(&contacts), (3, 2, 9));
}

#[test]
fn ten_meter_and_psk_clubs() {
    let ten = Entry::new(
        "10-10 International Winter Phone QSO Party",
        "US",
        "PAT 9999 CT",
    );
    assert_eq!(
        ten.scores(&[
            (("K1ABC", "US", "10M", "SSB", "SAM 1234 MA"), Ok(2)),
            (("K1ABD", "US", "10M", "SSB", "KIM 0 RI"), Ok(1)),
            (("K1ABC", "US", "10M", "FM", "SAM 1234 MA"), Err("dupe")),
        ]),
        (3, 0, 3)
    );
    let sprint = Entry::new("10-10 International Day Sprint", "US", "PAT 9999 CT");
    assert_eq!(
        sprint.scores(&[
            (("K1ABC", "US", "10M", "CW", "SAM 1234 MA"), Ok(2)),
            (
                ("K1ABD", "US", "10M", "FT8", "KIM 12 RI"),
                Err("does not count")
            ),
        ]),
        (2, 0, 2)
    );
    let valentine = Entry::new("PODXS 070 Club Valentine Sprint", "US", "OM CT");
    assert_eq!(
        valentine.scores(&[
            (("K1ABC", "US", "80M", "PSK31", "YL MA"), Ok(2)),
            (("F5ABC", "France", "80M", "PSK31", "OM F"), Ok(1)),
            (
                ("K1ABD", "US", "80M", "RTTY", "OM RI"),
                Err("does not count")
            ),
            (
                ("K1ABE", "US", "80M", "PSK63", "OM RI"),
                Err("does not count")
            ),
        ]),
        // Massachusetts, France and the United States.
        (3, 3, 9)
    );
    let patrick = Entry::new("PODXS 070 Club St. Patrick's Day Contest", "US", "CT");
    assert_eq!(
        patrick.scores(&[
            (("K1ABC", "US", "20M", "PSK31", "DC"), Ok(1)),
            (("K1ABD", "US", "20M", "PSK31", "MD"), Ok(1)),
        ]),
        (2, 2, 4)
    );
    let weekend = Entry::new("PODXS 070 Club Three Day Weekend", "US", "9999");
    assert_eq!(
        weekend.scores(&[
            (("K1ABC", "US", "20M", "PSK31", "1234"), Ok(1)),
            (("K1ABC", "US", "40M", "PSK31", "1234"), Ok(1)),
            (("K1ABD", "US", "40M", "PSK31", "0000"), Ok(1)),
            (("K1ABE", "US", "40M", "PSK31", "0000"), Ok(1)),
        ]),
        (4, 2, 8)
    );
    let triple = Entry::new("PODXS 070 Club Triple Play Low Band Sprint", "US", "CT");
    assert_eq!(
        triple.scores(&[
            (("K1ABC", "US", "160M", "PSK31", "MA"), Ok(3)),
            (("K1ABC", "US", "80M", "PSK31", "MA"), Ok(2)),
            (("K1ABC", "US", "40M", "PSK31", "MA"), Ok(1)),
        ]),
        (6, 2, 12)
    );
}

#[test]
fn contests_with_japan_and_with_asia() {
    let abroad = Entry::new("Japan International DX Contest, CW", "US", "5");
    assert_eq!(
        abroad.scores(&[
            (("JA1ABC", "Japan", "160M", "CW", "10"), Ok(4)),
            (("JA1ABC", "Japan", "20M", "CW", "10"), Ok(1)),
            (("JA1ABD", "Japan", "20M", "CW", "10"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "14"), Err("Japan")),
        ]),
        (6, 2, 12)
    );
    let japan = Entry::new("Japan International DX Contest, Phone", "Japan", "10");
    assert_eq!(
        japan.scores(&[
            (("K1ABC", "US", "80M", "SSB", "5"), Ok(2)),
            (("W6ABC", "US", "80M", "SSB", "3"), Ok(2)),
            (("JA1ABC", "Japan", "80M", "SSB", "10"), Err("Japan")),
        ]),
        // One country and two zones.
        (4, 3, 12)
    );
    let korea = Entry::new("All Asian DX Contest, CW", "Korea", "40");
    assert_eq!(
        korea.scores(&[
            (("JA1ABC", "Japan", "160M", "CW", "33"), Ok(3)),
            (("K1ABC", "US", "160M", "CW", "01"), Ok(9)),
            (("K1ABC", "US", "20M", "CW", "01"), Ok(3)),
            (("HL1ABC", "Korea", "20M", "CW", "50"), Err("own country")),
        ]),
        (15, 3, 45)
    );
    let outside = Entry::new("All Asian DX Contest, Phone", "US", "40");
    assert_eq!(
        outside.scores(&[
            (("JA1ABC", "Japan", "80M", "SSB", "33"), Ok(2)),
            (("JH1ABC", "Japan", "80M", "SSB", "60"), Ok(2)),
            (("F5ABC", "France", "80M", "SSB", "60"), Err("Asia")),
        ]),
        (4, 2, 8)
    );
    let rtty = Entry::new("JARL World Wide RTTY Contest", "US", "40");
    assert_eq!(
        rtty.scores(&[
            // Areas 1 and 0 of Japan, area 1 of the United States, France.
            (("JA1ABC", "Japan", "20M", "RTTY", "33"), Ok(3)),
            (("8J20ABC", "Japan", "20M", "RTTY", "33"), Ok(3)),
            (("K1ABC", "US", "20M", "RTTY", "33"), Ok(2)),
            (("W1ABC", "US", "20M", "RTTY", "33"), Ok(2)),
            (("F5ABC", "France", "20M", "RTTY", "33"), Ok(3)),
        ]),
        (13, 4, 52)
    );
}

#[test]
fn scandinavia_and_oceania() {
    let outside = Entry::new("Scandinavian Activity Contest, CW", "US", "1");
    assert_eq!(
        outside.scores(&[
            (("OZ1ABC", "Denmark", "80M", "CW", "1"), Ok(3)),
            // The first figure is the area.
            (("OZ150ABC", "Denmark", "80M", "CW", "2"), Ok(3)),
            (("OZ1ABC", "Denmark", "20M", "CW", "9"), Ok(1)),
            (("SM3ABC", "Sweden", "20M", "CW", "9"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "9"), Err("Scandinavia")),
        ]),
        (8, 3, 24)
    );
    let inside = Entry::new("Scandinavian Activity Contest, SSB", "Sweden", "1");
    assert_eq!(
        inside.scores(&[
            (("F5ABC", "France", "80M", "SSB", "1"), Ok(2)),
            (("K1ABC", "US", "80M", "SSB", "1"), Ok(3)),
            (("OZ1ABC", "Denmark", "80M", "SSB", "1"), Err("Scandinavia")),
        ]),
        (5, 2, 10)
    );
    let oceania = Entry::new("Oceania DX Contest, CW", "US", "1");
    assert_eq!(
        oceania.scores(&[
            (("VK2ABC", "Australia", "160M", "CW", "1"), Ok(20)),
            (("VK2ABC", "Australia", "40M", "CW", "1"), Ok(5)),
            (("VK2ABD", "Australia", "40M", "CW", "1"), Ok(5)),
            (("F5ABC", "France", "40M", "CW", "1"), Err("Oceania")),
        ]),
        (30, 2, 60)
    );
}

#[test]
fn belgian_contests() {
    let outside = Entry::new("UBA DX Contest, CW", "US", "1");
    assert_eq!(
        outside.scores(&[
            // The section and the prefix.
            (("ON4ABC", "Belgium", "20M", "CW", "1 TLS"), Ok(10)),
            (("ON4ABD", "Belgium", "20M", "CW", "1 XXX"), Ok(10)),
            (("F5ABC", "France", "20M", "CW", "7"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "7"), Ok(1)),
            (("UA1ABC", "Russia", "20M", "CW", "7"), Err("no points")),
        ]),
        (24, 3, 72)
    );
    let belgium = Entry::new("UBA DX Contest, SSB", "Belgium", "1 TLS");
    assert_eq!(
        belgium.scores(&[
            (("ON4ABC", "Belgium", "20M", "SSB", "1 TLS"), Ok(1)),
            (("F5ABC", "France", "20M", "SSB", "7"), Ok(2)),
            (("K1ABC", "US", "20M", "SSB", "7"), Ok(3)),
        ]),
        (6, 4, 24)
    );
    let psk = Entry::new("UBA PSK63 Prefix Contest", "US", "1");
    assert_eq!(
        psk.scores(&[
            (("ON4ABC", "Belgium", "20M", "PSK63", "TLS"), Ok(1)),
            (("F5ABC", "France", "20M", "PSK63", "7"), Ok(1)),
            (
                ("F5ABD", "France", "20M", "PSK31", "7"),
                Err("does not count")
            ),
        ]),
        (2, 3, 6)
    );
    let on = Entry::new("UBA ON Contest, 2 m", "France", "1");
    assert_eq!(
        on.scores(&[
            (("ON4ABC", "Belgium", "2M", "CW", "1 TLS"), Ok(3)),
            (("ON4ABC", "Belgium", "2M", "SSB", "2 TLS"), Ok(3)),
            (("F5ABC", "France", "2M", "SSB", "2"), Err("Belgium")),
        ]),
        (6, 2, 12)
    );
    let spring = Entry::new("UBA Spring Contest, 80 m CW", "Belgium", "1 TLS");
    assert_eq!(
        spring.scores(&[
            (("ON4ABC", "Belgium", "80M", "CW", "1 XXX"), Ok(3)),
            (("F5ABC", "France", "80M", "CW", "2"), Ok(3)),
        ]),
        (6, 2, 12)
    );
}

#[test]
fn german_contests() {
    let outside = Entry::new("Worked All Germany Contest (WAG)", "US", "1");
    assert_eq!(
        outside.scores(&[
            (("DL1ABC", "Germany", "20M", "CW", "L04"), Ok(3)),
            // The same district, and one without a district.
            (("DL1ABD", "Germany", "20M", "CW", "L12"), Ok(3)),
            (("DL1ABE", "Germany", "20M", "CW", "NM"), Ok(3)),
            (("DL1ABC", "Germany", "20M", "SSB", "L04"), Ok(3)),
            (("F5ABC", "France", "20M", "CW", "3"), Err("Germany")),
        ]),
        (12, 2, 24)
    );
    let inside = Entry::new("Worked All Germany Contest (WAG)", "Germany", "L04");
    assert_eq!(
        inside.scores(&[
            (("DL1ABC", "Germany", "20M", "CW", "L04"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "3"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "3"), Ok(5)),
        ]),
        (9, 3, 27)
    );
    for name in ["DARC Christmas Contest", "DARC Easter Contest"] {
        let entry = Entry::new(name, "Germany", "L04");
        assert_eq!(
            entry.scores(&[
                (("DL1ABC", "Germany", "80M", "CW", "L04"), Ok(1)),
                (("DL1ABD", "Germany", "80M", "CW", "NM"), Ok(1)),
                (("F5ABC", "France", "80M", "SSB", "3"), Ok(1)),
            ]),
            // The DOK and the two prefixes.
            (3, 3, 9),
            "{name}"
        );
    }
    let ten = Entry::new("DARC 10-Meter Contest", "US", "1");
    assert_eq!(
        ten.scores(&[
            (("DL1ABC", "Germany", "10M", "CW", "1 L04"), Ok(1)),
            (("DL1ABC", "Germany", "10M", "SSB", "2 L04"), Ok(1)),
            (("F5ABC", "France", "10M", "SSB", "3"), Ok(1)),
        ]),
        (3, 5, 15)
    );
    let ft4 = Entry::new("DARC FT4 Contest", "Germany", "JO31");
    assert_eq!(
        ft4.scores(&[
            (("F5ABC", "France", "80M", "FT4", "JN18"), Ok(1)),
            (("F5ABC", "France", "40M", "FT4", "JN18"), Ok(1)),
        ]),
        (2, 2, 4)
    );
}

#[test]
fn slow_speed_tests() {
    let test = Entry::new("K1USN Slow Speed Test (SST)", "US", "PAT CT");
    assert_eq!(
        test.scores(&[
            (("K1ABC", "US", "20M", "CW", "SAM MA"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "SAM MA"), Ok(1)),
            (("VE3ABC", "Canada", "20M", "CW", "KIM ON"), Ok(1)),
            (("KH6ABC", "Hawaii", "20M", "CW", "LOU DX"), Ok(1)),
        ]),
        (4, 3, 12)
    );
    let mut open = Entry::new("K1USN Slow Speed Open (SSO)", "US", "PAT CT");
    open.power = Some("15 words a minute or slower");
    assert_eq!(
        open.scores(&[
            (("K1USN", "US", "20M", "CW", "SAM MA"), Ok(1)),
            (("K1USN", "US", "40M", "CW", "SAM MA"), Ok(1)),
        ]),
        (2, 1, 4 + 100)
    );
}

#[test]
fn bartg_multiplies_by_the_continents_too() {
    let hf = Entry::new("BARTG HF RTTY Contest", "England", "1 1944");
    assert_eq!(
        hf.scores(&[
            // The country and its call area on each band, and two continents.
            (("K1ABC", "US", "20M", "RTTY", "12 1944"), Ok(1)),
            (("K1ABC", "US", "40M", "RTTY", "12 1950"), Ok(1)),
            (("F5ABC", "France", "20M", "RTTY", "8 1944"), Ok(1)),
        ]),
        (3, 5, 3 * 5 * 2)
    );
    let sprint = Entry::new("BARTG Sprint Contest", "England", "1");
    assert_eq!(
        sprint.scores(&[
            (("K1ABC", "US", "20M", "RTTY", "12"), Ok(1)),
            (("K1ABC", "US", "40M", "RTTY", "12"), Ok(1)),
        ]),
        (2, 2, 4)
    );
    let mut session = sprint.session();
    let first = session.log(sprint.qso(("F5ABC", "France", "20M", "RTTY", "1")));
    assert!(first.new_multiplier);
    assert_eq!(
        session
            .by_band()
            .iter()
            .map(|b| b.multipliers)
            .sum::<usize>(),
        1
    );
    let psk = Entry::new("BARTG Sprint PSK63 Contest", "England", "1");
    assert_eq!(
        psk.scores(&[(("F5ABC", "France", "20M", "PSK63", "1"), Ok(1))]),
        (1, 1, 1)
    );
}

#[test]
fn sartg_contests() {
    let world = Entry::new("SARTG World Wide RTTY Contest", "England", "1").at("0400");
    assert_eq!(
        world.scores(&[
            (("G4ABC", "England", "20M", "RTTY", "1"), Ok(5)),
            (("F5ABC", "France", "20M", "RTTY", "1"), Ok(10)),
            (("K1ABC", "US", "20M", "RTTY", "1"), Ok(15)),
        ]),
        (30, 4, 120)
    );
    // 2 January 2027 is a Saturday: a rest from 0800 to 1600.
    let rest = Entry::new("SARTG World Wide RTTY Contest", "England", "1").at("0930");
    let mut session = rest.session();
    let seen = session.log(rest.qso(("F5ABC", "France", "20M", "RTTY", "1")));
    assert!(seen.not_counted.is_some());
    let year = Entry::new("SARTG New Year RTTY Contest", "England", "1 PAT");
    assert_eq!(
        year.scores(&[
            (("SM3ABC", "Sweden", "80M", "RTTY", "1 SAM"), Ok(1)),
            (("SM4ABC", "Sweden", "80M", "RTTY", "1 KIM"), Ok(1)),
            (("7S3ABC", "Sweden", "80M", "RTTY", "1 LOU"), Ok(1)),
            (("F5ABC", "France", "80M", "RTTY", "1 ALEX"), Ok(1)),
        ]),
        (4, 3, 12)
    );
}

#[test]
fn spanish_contests() {
    let rtty = Entry::new("EA RTTY Contest", "US", "1");
    assert_eq!(
        rtty.scores(&[
            // The province and the country.
            (("EA4ABC", "Spain", "20M", "RTTY", "M"), Ok(3)),
            (("EA4URE", "Spain", "20M", "RTTY", "HQ"), Ok(3)),
            // The country and the call area.
            (("JA1ABC", "Japan", "20M", "RTTY", "3"), Ok(1)),
        ]),
        (7, 5, 35)
    );
    let psk = Entry::new("EA PSK63 Contest", "Spain", "M");
    assert_eq!(
        psk.scores(&[
            (("EA4ABC", "Spain", "20M", "PSK63", "M"), Ok(2)),
            (("F5ABC", "France", "20M", "PSK63", "3"), Ok(1)),
        ]),
        (3, 3, 9)
    );
    for (name, mode) in [("CW", "CW"), ("SSB", "SSB")] {
        let king = Entry::new(&format!("King of Spain Contest, {name}"), "US", "1");
        assert_eq!(
            king.scores(&[
                (("EA4ABC", "Spain", "160M", mode, "M"), Ok(3)),
                (("EF0F", "Spain", "20M", mode, "SMR"), Ok(3)),
                (("F5ABC", "France", "20M", mode, "3"), Ok(1)),
            ]),
            (7, 3, 21)
        );
    }
}

#[test]
fn contests_of_central_europe() {
    let hungary = Entry::new("HA-DX Contest", "France", "1");
    assert_eq!(
        hungary.scores(&[
            (("HA5ABC", "Hungary", "20M", "CW", "BP"), Ok(10)),
            (("HA5ABC", "Hungary", "20M", "SSB", "BP"), Ok(10)),
            (("DL5ABC", "Germany", "20M", "CW", "4"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "4"), Ok(5)),
        ]),
        (27, 3, 81)
    );
    let czech = Entry::new("OK/OM DX Contest, CW", "France", "1");
    assert_eq!(
        czech.scores(&[
            (("OK1ABC", "Czechia", "20M", "CW", "APA"), Ok(10)),
            (("OM3ABC", "Slovakia", "20M", "CW", "BAA"), Ok(10)),
            (("F5ABD", "France", "20M", "CW", "4"), Ok(1)),
            (("DL5ABC", "Germany", "20M", "CW", "4"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "4"), Ok(5)),
            (("UA1ABC", "Russia", "20M", "CW", "4"), Err("annulled")),
        ]),
        (29, 7, 203)
    );
    let home = Entry::new("OK/OM DX Contest, SSB", "Czechia", "APA");
    assert_eq!(
        home.scores(&[
            (("OK1ABC", "Czechia", "20M", "SSB", "APA"), Ok(2)),
            (("OM3ABC", "Slovakia", "20M", "SSB", "BAA"), Ok(3)),
        ]),
        (5, 4, 20)
    );
    let poland = Entry::new("SP DX Contest", "France", "1");
    assert_eq!(
        poland.scores(&[
            (("SP1ABC", "Poland", "20M", "CW", "Z"), Ok(3)),
            (("SP1ABC", "Poland", "20M", "SSB", "Z"), Ok(3)),
            (("DL5ABC", "Germany", "20M", "CW", "4"), Err("Poland")),
        ]),
        (6, 1, 6)
    );
    let inside = Entry::new("SP DX Contest", "Poland", "Z");
    assert_eq!(
        inside.scores(&[
            (("F5ABC", "France", "20M", "CW", "3"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "4"), Ok(3)),
        ]),
        (4, 2, 8)
    );
    let croatia = [
        (("9A1ABC", "Croatia", "80M", "CW", "ZG"), Ok(10)),
        (("K1ABC", "US", "80M", "CW", "8"), Ok(6)),
        (("DL5ABC", "Germany", "20M", "CW", "28"), Ok(1)),
    ];
    // The plate, two zones and three countries.
    let day = Entry::new("9A DX Contest", "France", "27");
    assert_eq!(day.scores(&croatia), (17, 6, 102));
    let night = croatia.map(|(contact, points)| (contact, points.map(|p: u32| p + 2)));
    let entry = Entry::new("9A DX Contest", "France", "27").at("2300");
    assert_eq!(entry.scores(&night), (23, 6, 138));
}

#[test]
fn nordic_and_british_contests() {
    let baltic = Entry::new("NRAU-Baltic Contest, CW", "Estonia", "1 TL");
    assert_eq!(
        baltic.scores(&[
            (("SM5ABC", "Sweden", "80M", "CW", "3 SL"), Ok(2)),
            (("ES1ABC", "Estonia", "80M", "CW", "3 TL"), Ok(2)),
            (("F5ABC", "France", "80M", "CW", "3"), Err("Nordic")),
        ]),
        (4, 2, 8)
    );
    let contacts = [
        (("K1ABC", "US", "80M", "CW", "3"), Ok(8)),
        (("F5ABC", "France", "20M", "CW", "3"), Ok(2)),
        (("G4ABC", "England", "20M", "CW", "3 OX"), Ok(2)),
    ];
    let home = Entry::new("UK/EI DX Contest, CW", "England", "1 OX");
    assert_eq!(home.scores(&contacts), (12, 3, 36));
    let night = contacts.map(|(contact, points)| (contact, points.map(|p: u32| 2 * p)));
    let late = Entry::new("UK/EI DX Contest, CW", "England", "1 OX").at("0459");
    assert_eq!(late.scores(&night), (24, 3, 72));
    let away = Entry::new("UK/EI DX Contest, SSB", "US", "1");
    assert_eq!(
        away.scores(&[
            (("G4ABC", "England", "80M", "SSB", "3 OX"), Ok(8)),
            (("F5ABC", "France", "80M", "SSB", "3"), Ok(4)),
            (("K1ABC", "US", "20M", "SSB", "3"), Ok(1)),
        ]),
        (13, 3, 39)
    );
    let hour = Entry::new("UKEICC 80 Meter Contest, CW", "England", "IO91WM");
    assert_eq!(
        hour.scores(&[
            (("G4ABC", "England", "80M", "CW", "IO91WM"), Ok(1)),
            (("DL5ABC", "Germany", "80M", "CW", "JO62QM"), Ok(2)),
            // 5500 km, and ten points at the most.
            (("K1ABC", "US", "80M", "CW", "FN31PR"), Ok(10)),
            (("GM5GEI", "England", "80M", "CW", "IO85AA"), Ok(15)),
        ]),
        (28, 0, 28)
    );
}

#[test]
fn german_telegraphy_and_australia_day() {
    let year = Entry::new("AGCW Happy New Year Contest", "Germany", "1/9999");
    assert_eq!(
        year.scores(&[
            (("DL5ABC", "Germany", "80M", "CW", "067/2583"), Ok(1)),
            (("DL5ABC", "Germany", "40M", "CW", "070/2583"), Ok(1)),
            (("F5ABC", "France", "40M", "CW", "3"), Ok(1)),
        ]),
        (3, 2, 6)
    );
    let party = Entry::new("AGCW QRP/QRP Party", "Germany", "1 A");
    assert_eq!(
        party.scores(&[
            (("DL5ABC", "Germany", "80M", "CW", "4 A"), Ok(2)),
            (("F5ABC", "France", "80M", "CW", "4 B"), Ok(1)),
        ]),
        (3, 2, 6)
    );
    let qrp = Entry::new("AGCW QRP Contest", "Germany", "1 QRP 9999");
    assert_eq!(
        qrp.scores(&[
            (("DL5ABC", "Germany", "80M", "CW", "4 VLP 1234"), Ok(3)),
            (("DL5ABD", "Germany", "80M", "CW", "4 QRO NM"), Ok(2)),
            (("DL5ABE", "Germany", "80M", "CW", "4 MP 12"), Ok(2)),
        ]),
        (7, 2, 14)
    );
    let loud = Entry::new("AGCW QRP Contest", "Germany", "1 QRO NM");
    let mut session = loud.session();
    let seen = session.log(loud.qso(("DL5ABC", "Germany", "80M", "CW", "4 QRO 12")));
    assert_eq!(seen.points, 0);
    let dtc = Entry::new("German Telegraphy Contest (DTC)", "France", "");
    assert_eq!(
        dtc.scores(&[
            (("DL5ABC", "Germany", "80M", "CW", "HH"), Ok(1)),
            (("DL0AGC", "Germany", "80M", "CW", "MZ"), Ok(2)),
            (("F5ABC", "France", "80M", "CW", ""), Err("Germany")),
        ]),
        (3, 0, 3)
    );
    let day = Entry::new("WIA Australia Day Contest", "Australia", "QF56");
    assert_eq!(
        day.scores(&[
            (("VK2ABC", "Australia", "40M", "CW", "QF56"), Ok(1)),
            // The next square, 2 degrees west at 33.5 degrees south: 185.4 km.
            (("VK2ABD", "Australia", "40M", "CW", "QF46"), Ok(185)),
        ]),
        (186, 0, 186)
    );
    let digital = Entry::new("WIA Australia Day Contest, FT8 and FT4", "US", "FN31");
    let mut session = digital.session();
    let seen = session.log(digital.qso(("K1ABC", "US", "20M", "FT8", "FN42")));
    assert!(seen.not_counted.unwrap().contains("Australia"));
}

#[test]
fn contests_of_the_european_union_and_south_east() {
    let europe = Entry::new("EU-DX Contest", "France", "FR08");
    assert_eq!(
        europe.scores(&[
            // The region and the country.
            (("DL5ABC", "Germany", "20M", "CW", "DE02"), Ok(10)),
            (("F5ABD", "France", "20M", "CW", "FR01"), Ok(2)),
            (("9A1ABC", "Croatia", "20M", "SSB", "HR01"), Ok(10)),
            (("UA1ABC", "Russia", "20M", "CW", "29"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "8"), Ok(5)),
        ]),
        (30, 8, 240)
    );
    let romania = Entry::new("YO DX HF Contest", "France", "1");
    assert_eq!(
        romania.scores(&[
            (("YO3ABC", "Romania", "20M", "CW", "BU"), Ok(8)),
            (("YO3ABC", "Romania", "20M", "SSB", "BU"), Ok(8)),
            (("K1ABC", "US", "20M", "CW", "4"), Ok(4)),
            (("F5ABD", "France", "20M", "CW", "4"), Ok(1)),
        ]),
        (21, 4, 84)
    );
    let bulgaria = Entry::new("LZ DX Contest", "France", "27");
    assert_eq!(
        bulgaria.scores(&[
            (("LZ1ABC", "Bulgaria", "20M", "CW", "SF"), Ok(10)),
            (("DL5ABC", "Germany", "20M", "CW", "28"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "8"), Ok(3)),
        ]),
        (14, 3, 42)
    );
    let turkey = Entry::new("Türkiye HF Contest", "France", "1");
    assert_eq!(
        turkey.scores(&[
            (("TA2ABC", "Türkiye", "80M", "CW", "06"), Ok(20)),
            (("TA2ABC", "Türkiye", "20M", "SSB", "06"), Ok(10)),
            (("DL5ABC", "Germany", "20M", "CW", "34"), Ok(3)),
        ]),
        (33, 5, 165)
    );
    let champion = Entry::new("European HF Championship", "France", "82");
    assert_eq!(
        champion.scores(&[
            (("DL5ABC", "Germany", "20M", "CW", "07"), Ok(1)),
            (("DL5ABC", "Germany", "20M", "SSB", "07"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "82"), Err("Europe")),
        ]),
        (2, 1, 2)
    );
    let baltic = Entry::new("Baltic Contest", "France", "1");
    assert_eq!(
        baltic.scores(&[
            (("ES1ABC", "Estonia", "80M", "CW", "1"), Ok(10)),
            (("ES1ABC", "Estonia", "80M", "SSB", "2"), Ok(10)),
            (("DL5ABC", "Germany", "80M", "CW", "1"), Ok(1)),
            (("UA1ABC", "Russia", "80M", "CW", "1"), Err("Russia")),
        ]),
        (21, 0, 21)
    );
}

#[test]
fn contests_of_south_america_africa_and_asia() {
    let ten = Entry::new("South America 10 Meter Contest", "US", "5");
    assert_eq!(
        ten.scores(&[
            (("PY2ABC", "Brazil", "10M", "CW", "11"), Ok(4)),
            (("F5ABC", "France", "10M", "CW", "14"), Ok(2)),
            (("K1ABC", "US", "10M", "CW", "5"), Ok(0)),
        ]),
        (6, 6, 36)
    );
    let mineira = Entry::new("CQMM DX Contest", "US", "NA");
    assert_eq!(
        mineira.scores(&[
            // A prefix on each band, and the country once.
            (("PY2ABC", "Brazil", "20M", "CW", "SA"), Ok(3)),
            (("PY2ABC", "Brazil", "40M", "CW", "SA"), Ok(6)),
            (("F5ABC", "France", "20M", "CW", "EUQ"), Ok(10)),
            (("VE3ABC", "Canada", "80M", "CW", "NAC"), Ok(4)),
        ]),
        (23, 5, 115)
    );
    let africa = Entry::new("Africa All Mode International DX Contest", "US", "1");
    assert_eq!(
        africa.scores(&[
            (("ZS1ABC", "South Africa", "20M", "CW", "1"), Ok(1)),
            (("ZS1ABC", "South Africa", "20M", "SSB", "2"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "2"), Ok(1)),
        ]),
        (3, 2, 6)
    );
    let weekly = Entry::new("A1 Club Weekly Contest (AWT)", "Japan", "PAT");
    assert_eq!(
        weekly.scores(&[
            (("JA1ABC", "Japan", "40M", "CW", "SAM"), Ok(1)),
            (("JA1ABC", "Japan", "20M", "CW", "SAM"), Ok(1)),
        ]),
        (2, 1, 2)
    );
    let sprint = Entry::new("Asia-Pacific Sprint, CW", "US", "1");
    assert_eq!(
        sprint.scores(&[
            (("JA1ABC", "Japan", "20M", "CW", "1"), Ok(1)),
            (("UA0ABC", "Asiatic Russia", "20M", "CW", "1"), Ok(1)),
            (
                ("UA9ABC", "Asiatic Russia", "20M", "CW", "1"),
                Err("region")
            ),
            (("F5ABC", "France", "20M", "CW", "1"), Err("region")),
        ]),
        (2, 2, 4)
    );
    for (name, more) in [("KCJ Contest", 2), ("KCJ Top Band Contest", 1)] {
        let band = if more == 2 { "40M" } else { "160M" };
        let away = Entry::new(name, "US", "05");
        assert_eq!(
            away.scores(&[
                (("JA1ABC", "Japan", "160M", "CW", "TK"), Ok(2)),
                (("F5ABC", "France", "160M", "CW", "14"), Ok(1)),
            ]),
            (3, 1, 3)
        );
        let home = Entry::new(name, "Japan", "TK");
        let score = home.scores(&[
            (("JA6ABC", "Japan", "160M", "CW", "NS"), Ok(1)),
            (("K1ABC", "US", band, "CW", "05"), Ok(2)),
        ]);
        assert_eq!(score, (3, 2, 6));
    }
}

#[test]
fn contests_of_russia_kazakhstan_and_the_netherlands() {
    let russia = Entry::new("Russian DX Contest", "France", "1");
    assert_eq!(
        russia.scores(&[
            (("UA1ABC", "Russia", "20M", "CW", "SP"), Ok(10)),
            (("UA3ABC", "Russia", "20M", "SSB", "MO"), Ok(10)),
            (("UA0ABC", "Asiatic Russia", "20M", "CW", "PK"), Ok(10)),
            (("F5ABD", "France", "20M", "CW", "4"), Ok(2)),
            (("DL5ABC", "Germany", "20M", "CW", "4"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "4"), Ok(5)),
        ]),
        (40, 8, 320)
    );
    let inside = Entry::new("Russian DX Contest", "Russia", "SP");
    assert_eq!(
        inside.scores(&[
            (("UA3ABC", "Russia", "20M", "CW", "MO"), Ok(2)),
            (("UA0ABC", "Asiatic Russia", "20M", "CW", "PK"), Ok(5)),
            (("DL5ABC", "Germany", "20M", "CW", "4"), Ok(3)),
        ]),
        (10, 5, 50)
    );
    let kazakhstan = Entry::new("UN DX Contest", "France", "1");
    assert_eq!(
        kazakhstan.scores(&[
            (("UN7ABC", "Kazakhstan", "20M", "CW", "L17"), Ok(10)),
            (("UN7ABD", "Kazakhstan", "20M", "CW", "L18"), Ok(10)),
            (("K1ABC", "US", "20M", "CW", "17"), Ok(5)),
        ]),
        (25, 4, 100)
    );
    let dutch = Entry::new("PACC Contest", "France", "1");
    assert_eq!(
        dutch.scores(&[
            (("PA3ABC", "Netherlands", "20M", "CW", "UT"), Ok(1)),
            (("PA3ABC", "Netherlands", "20M", "SSB", "UT"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "1"), Err("Dutch")),
        ]),
        (2, 2, 4)
    );
    let home = Entry::new("PACC Contest", "Netherlands", "UT");
    assert_eq!(
        home.scores(&[
            (("PA3ABD", "Netherlands", "20M", "CW", "UT"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "1"), Ok(1)),
            (("K2ABC", "US", "20M", "CW", "1"), Ok(1)),
        ]),
        (3, 3, 9)
    );
    let digital = Entry::new("PACCdigi Contest", "France", "1");
    assert_eq!(
        digital.scores(&[
            (("PA3ABC", "Netherlands", "20M", "FT8", "UT"), Ok(3)),
            (("PA3ABC", "Netherlands", "20M", "RTTY", "UT"), Ok(3)),
            (("K1ABC", "US", "20M", "FT4", "1"), Ok(1)),
        ]),
        (7, 2, 14)
    );
}

#[test]
fn youngsters_clubs_and_members() {
    let youth = Entry::new("Youngsters on the Air Contest (YOTA)", "France", "40");
    assert_eq!(
        youth.scores(&[
            (("DL5ABC", "Germany", "20M", "SSB", "11"), Ok(13)),
            (("DL5ABD", "Germany", "20M", "SSB", "16"), Ok(12)),
            (("DL5ABE", "Germany", "20M", "SSB", "17"), Ok(11)),
            (("K1ABC", "US", "20M", "CW", "25"), Ok(10)),
            (("K1ABD", "US", "20M", "CW", "26"), Ok(2)),
            (("DL5ABF", "Germany", "20M", "CW", "26"), Ok(1)),
        ]),
        (49, 5, 245)
    );
    let psk = Entry::new("EPC WW DX Contest", "France", "1");
    assert_eq!(
        psk.scores(&[
            (("DL5ABC", "Germany", "10M", "PSK125", "1"), Ok(3)),
            (("K1ABC", "US", "80M", "PSK125", "1"), Ok(6)),
            (("F5ABD", "France", "20M", "PSK125", "1"), Ok(1)),
        ]),
        (10, 3, 30)
    );
    // The sponsor's own example for a station that is no member: 38 points
    // and 8 multipliers.
    let rose = Entry::new("TRC DX Contest", "Bulgaria", "1");
    assert_eq!(
        rose.scores(&[
            (("LZ1ABC", "Bulgaria", "20M", "CW", "001"), Ok(1)),
            (("LZ3ABC", "Bulgaria", "20M", "CW", "001TRC"), Ok(10)),
            (("LZ1ABC", "Bulgaria", "20M", "SSB", "002"), Ok(1)),
            (("LZ3ABC", "Bulgaria", "20M", "SSB", "002TRC"), Ok(10)),
            (("K1ABC", "US", "20M", "CW", "001"), Ok(2)),
            (("K1ABC", "US", "20M", "SSB", "002"), Ok(2)),
            (("VE2ABC", "Canada", "20M", "CW", "001TRC"), Ok(10)),
            (("VE1ABC", "Canada", "20M", "CW", "002"), Ok(2)),
        ]),
        (38, 8, 304)
    );
    let member = Entry::new("TRC Digi Contest", "Bulgaria", "1TRC");
    assert_eq!(
        member.scores(&[
            (("LZ1ABC", "Bulgaria", "20M", "RTTY", "001"), Ok(1)),
            (("LZ3ABC", "Bulgaria", "20M", "RTTY", "001TRC"), Ok(1)),
            (("VE2ABC", "Canada", "20M", "RTTY", "001TRC"), Ok(1)),
            (("VE1ABC", "Canada", "20M", "RTTY", "002"), Ok(2)),
        ]),
        (5, 4, 20)
    );
    let party = Entry::new("DIG QSO Party, CW", "France", "").at("1300");
    assert_eq!(
        party.scores(&[
            (("DL5ABC", "Germany", "20M", "CW", "1234"), Ok(10)),
            (("DL5ABC", "Germany", "15M", "CW", "1234"), Ok(10)),
            (("DL5ABD", "Germany", "20M", "CW", ""), Ok(1)),
            (("DL5ABD", "Germany", "80M", "CW", ""), Err("1200 to 1700")),
        ]),
        (21, 3, 63)
    );
    let phone = Entry::new("DIG QSO Party, SSB", "France", "").at("0859");
    assert_eq!(
        phone.scores(&[(("DL5ABC", "Germany", "80M", "SSB", "1234"), Ok(10))]),
        (10, 2, 20)
    );
    let small = Entry::new("UFT QRP Contest", "France", "NM QRP").at("0700");
    assert_eq!(
        small.scores(&[
            (("F5ABC", "France", "20M", "CW", "12 QRP"), Ok(10)),
            (("F5ABD", "France", "20M", "CW", "NM QRO"), Ok(5)),
            (("F8UFT", "France", "20M", "CW", "1 QRO"), Ok(20)),
            (("K1ABC", "US", "20M", "CW", "NM QRP"), Ok(20)),
        ]),
        (55, 2, 110)
    );
}

#[test]
fn the_on5me_contest_starts_again_on_sunday() {
    let saturday = Entry::new("EUCW/UFT ON5ME 160 Meter Contest", "France", "PAT UFT 12");
    let mut session = saturday.session();
    let mut log = |date: &str, time: &'static str, call, place, received| {
        let entry = Entry::new("EUCW/UFT ON5ME 160 Meter Contest", "France", "PAT UFT 12");
        let mut qso = entry.at(time).qso((call, place, "160M", "CW", received));
        qso.qso_date = UtcDate::parse_adif(date).unwrap();
        session.log(qso)
    };
    let first = log("20270102", "2100", "F5ABC", "France", "SAM UFT 7");
    assert_eq!(
        (first.points, first.dupe, first.new_multiplier),
        (1, false, true)
    );
    assert!(log("20270102", "2200", "F5ABC", "France", "SAM UFT 7").dupe);
    let sunday = log("20270103", "0400", "F5ABC", "France", "SAM UFT 7");
    assert_eq!(
        (sunday.points, sunday.dupe, sunday.new_multiplier),
        (1, false, true)
    );
    let official = log("20270103", "0410", "DL0HSC", "Germany", "KIM HSC 1");
    assert_eq!((official.points, official.new_multiplier), (10, true));
    let stranger = log("20270103", "0420", "DL5ABC", "Germany", "LOU NM");
    assert_eq!((stranger.points, stranger.new_multiplier), (2, false));
    let score = session.score();
    assert_eq!((score.points, score.multipliers, score.total), (14, 3, 42));
}

#[test]
fn raem_counts_the_degrees_between_two_stations() {
    let entry = Entry::new("RAEM International HF Contest", "France", "1 49N2O");
    assert_eq!(
        entry.scores(&[
            // 8 degrees of latitude and 83 of longitude.
            (
                ("RW9ABC", "Asiatic Russia", "20M", "CW", "001 57N85O"),
                Ok(50 + 8 + 83)
            ),
            // East is O or E, and west and south are the other way.
            (
                ("ZL2ABC", "New Zealand", "20M", "CW", "1 40S175E"),
                Ok(50 + 89 + 173)
            ),
            (("K1ABC", "US", "20M", "CW", "7 42N71W"), Ok(50 + 7 + 73)),
            (("K1ABC", "US", "40M", "CW", "8 42N71W"), Ok(50 + 7 + 73)),
            // Within the polar circle, and the memorial station.
            (
                ("LA1ABC", "Norway", "20M", "CW", "9 70N25O"),
                Ok(150 + 21 + 23)
            ),
            (
                ("RAEM", "Russia", "20M", "CW", "10 56N38O"),
                Ok(350 + 7 + 36)
            ),
        ]),
        (1300, 0, 1300)
    );
    // The shorter way round.
    let fiji = Entry::new("RAEM International HF Contest", "New Zealand", "1 40S175O");
    assert_eq!(
        fiji.scores(&[(("K6ABC", "US", "20M", "CW", "1 38N122W"), Ok(50 + 78 + 63))]),
        (191, 0, 191)
    );
    let session = fiji.session();
    let typed = session.check(&fiji.qso(("K6ABC", "US", "20M", "CW", "1 38N")));
    assert!(typed.exchange.unwrap().contains("57N85O"));
}

#[test]
fn contests_of_indonesia_portugal_and_brazil() {
    let away = Entry::new("YB DX Contest, SSB", "France", "1");
    assert_eq!(
        away.scores(&[
            (("YB1ABC", "Indonesia", "20M", "SSB", "1"), Ok(10)),
            (("YB2ABC", "Indonesia", "20M", "SSB", "1"), Ok(10)),
            (("DL5ABC", "Germany", "20M", "SSB", "1"), Ok(2)),
            (("F5ABD", "France", "20M", "SSB", "1"), Ok(1)),
            (("K1ABC", "US", "20M", "SSB", "1"), Ok(3)),
        ]),
        // Two Indonesian prefixes and four countries.
        (26, 6, 156)
    );
    let home = Entry::new("YB DX Contest, RTTY", "Indonesia", "1");
    assert_eq!(
        home.scores(&[
            (("YB2ABC", "Indonesia", "20M", "RTTY", "1"), Ok(0)),
            (("VK2ABC", "Australia", "20M", "RTTY", "1"), Ok(5)),
            (("K1ABC", "US", "20M", "RTTY", "1"), Ok(10)),
        ]),
        (15, 6, 90)
    );
    let portugal = Entry::new("Portugal Day Contest", "France", "1");
    assert_eq!(
        portugal.scores(&[
            (("CT1ABC", "Portugal", "20M", "CW", "LX"), Ok(10)),
            (("CT1ABC", "Portugal", "20M", "SSB", "LX"), Ok(10)),
            (("K1ABC", "US", "20M", "CW", "1"), Ok(2)),
            (("DL5ABC", "Germany", "20M", "CW", "1"), Ok(1)),
        ]),
        // The district counts five, each country one.
        (23, 8, 184)
    );
    let brazil = Entry::new("LABRE DX Contest", "France", "EU");
    assert_eq!(
        brazil.scores(&[
            (("PY2ABC", "Brazil", "20M", "CW", "SP"), Ok(3)),
            (("PY2ABC", "Brazil", "40M", "CW", "SP"), Ok(6)),
            (("PT2AA", "Brazil", "20M", "CW", "HQ"), Ok(3)),
            (("DL5ABC", "Germany", "40M", "SSB", "EU"), Ok(4)),
        ]),
        (16, 6, 96)
    );
    let river = Entry::new("Battle of Jenipapo Contest", "Brazil", "12");
    assert_eq!(
        river.scores(&[
            (("PY2ABC", "Brazil", "20M", "CW", "15"), Ok(3)),
            (("PY2ABC", "Brazil", "20M", "SSB", "15"), Ok(3)),
        ]),
        (6, 2, 12)
    );
}

#[test]
fn gagarin_cup_and_russian_districts() {
    let space = Entry::new("Yuri Gagarin International DX Contest", "France", "27");
    assert_eq!(
        space.scores(&[
            // The sponsor's own example.
            (("K1ABC", "US", "80M", "SSB", "8"), Ok(24)),
            (("DL5ABC", "Germany", "40M", "CW", "28"), Ok(6)),
            (("R3HP", "Russia", "20M", "CW", "CG"), Ok(3)),
            (("RT2C", "Russia", "20M", "CW", "CU"), Ok(3)),
        ]),
        // Two zones, a special station and a cosmonaut who counts twice.
        (36, 5, 180)
    );
    let districts = Entry::new("Russian District Award Contest", "France", "1");
    assert_eq!(
        districts.scores(&[
            (("RA3ABC", "Russia", "20M", "CW", "TB02"), Ok(10)),
            (("RA3ABC", "Russia", "40M", "CW", "TB02"), Ok(10)),
            (("K1ABC", "US", "20M", "CW", "1"), Err("Russia")),
        ]),
        (20, 1, 20)
    );
    let inside = Entry::new("Russian District Award Contest", "Russia", "TB02");
    assert_eq!(
        inside.scores(&[
            (("RA9ABC", "Asiatic Russia", "20M", "CW", "SV12"), Ok(2)),
            (("DL5ABC", "Germany", "20M", "CW", "1"), Ok(3)),
        ]),
        (5, 3, 15)
    );
}

#[test]
fn contests_of_new_zealand_and_the_monday_contest() {
    const SHIELD: &str = "NZART Sangster Shield";
    let shield = Entry::new(SHIELD, "New Zealand", "1 50");
    let mut session = shield.session();
    let mut log = |time: &'static str, call, place, received| {
        let entry = Entry::new(SHIELD, "New Zealand", "1 50").at(time);
        let entry = session.log(entry.qso((call, place, "80M", "CW", received)));
        (entry.points, entry.dupe, entry.new_multiplier)
    };
    assert_eq!(
        log("0800", "ZL1ABC", "New Zealand", "001 3"),
        (5, false, true)
    );
    assert!(log("0829", "ZL1ABC", "New Zealand", "002 3").1);
    assert_eq!(
        log("0830", "ZL1ABC", "New Zealand", "003 03"),
        (5, false, false)
    );
    // Your own branch brings points and no multiplier.
    assert_eq!(
        log("0831", "ZL2ABC", "New Zealand", "001 50"),
        (5, false, false)
    );
    assert_eq!(
        log("0832", "VK2ABC", "Australia", "001"),
        (10, false, false)
    );
    let memorial = Entry::new("NZART Memorial Contest", "New Zealand", "1").at("0800");
    assert_eq!(
        memorial.scores(&[
            (("ZL1ABC", "New Zealand", "80M", "CW", "1"), Ok(2)),
            (("ZL1ABC", "New Zealand", "80M", "SSB", "2"), Ok(1)),
            (("K1ABC", "US", "80M", "CW", "1"), Ok(2)),
        ]),
        (5, 2, 10)
    );
    let field = Entry::new("Jock White Memorial Field Day", "New Zealand", "1 50").at("0300");
    assert_eq!(
        field.scores(&[
            (("ZL1ABC", "New Zealand", "80M", "CW", "1 3"), Ok(5)),
            (("ZL1ABC", "New Zealand", "80M", "SSB", "2 3"), Ok(3)),
            (("ZL3ABC", "New Zealand", "80M", "SSB", "1 00"), Ok(3)),
        ]),
        (11, 2, 22)
    );
    let angel = Entry::new("WIA Harry Angel Memorial Sprint", "Australia", "1");
    assert_eq!(
        angel.scores(&[
            (("ZL1ABC", "New Zealand", "80M", "CW", "1"), Ok(2)),
            (("ZL1ABC", "New Zealand", "80M", "SSB", "2"), Ok(1)),
        ]),
        (3, 0, 3)
    );
    let monday = Entry::new("OK1WC Memorial Contest (MWC)", "Czechia", "1");
    assert_eq!(
        monday.scores(&[
            (("OK1ABC", "Czechia", "80M", "CW", "1"), Ok(1)),
            (("OK2XYC/P", "Czechia", "80M", "CW", "1"), Ok(1)),
            (("DL/OK1ABX", "Germany", "80M", "CW", "1"), Ok(1)),
            (("OK1ABC", "Czechia", "40M", "CW", "2"), Ok(1)),
        ]),
        // C and X on 80 m, C on 40 m.
        (4, 3, 12)
    );
}

#[test]
fn islands_count_five_and_their_state_too() {
    let mainland = Entry::new("U.S. Islands QSO Party", "US", "OH");
    assert_eq!(
        mainland.scores(&[
            (("K1ABC", "US", "20M", "CW", "ME ME012S"), Ok(5)),
            (("K1ABC", "US", "20M", "SSB", "ME ME012S"), Ok(5)),
            (("K2ABC", "US", "20M", "SSB", "NY"), Err("island")),
        ]),
        (10, 4, 40)
    );
    let island = Entry::new("U.S. Islands QSO Party", "US", "ME ME012S");
    assert_eq!(
        island.scores(&[
            (("K2ABC", "US", "20M", "SSB", "NY"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "DX"), Ok(2)),
            (("KH2ABC", "Guam", "20M", "FT8", "GU003S"), Ok(5)),
        ]),
        (8, 2, 16)
    );
}

#[test]
fn rsgb_club_contests_count_contacts_and_the_society_station() {
    let afs = Entry::new(
        "RSGB Affiliated Societies Contest (AFS), CW",
        "England",
        "1",
    );
    assert_eq!(
        afs.scores(&[
            (("G4ABC", "England", "80M", "CW", "3"), Ok(1)),
            (("G4ABC", "England", "40M", "CW", "17"), Ok(1)),
            (("G4ABC", "England", "40M", "CW", "18"), Err("dupe")),
            (("F5ABC", "France", "40M", "CW", "0"), Ok(1)),
            (("M0ABC", "England", "20M", "CW", "1"), Err("20m")),
        ]),
        (3, 0, 3)
    );
    let data = "RSGB 80 Meter Club Championship, data modes";
    let club = Entry::new(data, "Germany", "1");
    let ends = "UK or the Crown";
    assert_eq!(
        club.scores(&[
            (("G4ABC", "England", "80M", "RTTY", "3"), Ok(1)),
            (("G4ABC", "England", "80M", "PSK63", "4"), Ok(1)),
            (("GM6XX", "Scotland", "80M", "RTTY", "9"), Ok(5)),
            (("GM4ABC", "Shetland", "80M", "RTTY", "9"), Ok(1)),
            (("F5ABC", "France", "80M", "RTTY", "1"), Err(ends)),
            (("G4ABD", "England", "80M", "FT8", "1"), Err("FT8")),
        ]),
        (8, 0, 8)
    );
    let calls = Entry::new("RSGB Club Calls Contest", "England", "1 CM TFDX");
    assert_eq!(
        calls.scores(&[
            (("G4ABC", "England", "160M", "SSB", "3 CM ANDO"), Ok(8)),
            (("G4ABC", "England", "160M", "CW", "4 C ANDO"), Ok(8)),
            (("G4ABD", "England", "160M", "CW", "4 HQ ANDO"), Ok(28)),
            (("F5ABC", "France", "160M", "CW", "7 NC"), Ok(3)),
            (("G6XX", "England", "160M", "CW", "7 HQ RSGB"), Ok(53)),
        ]),
        (100, 0, 100)
    );
}

#[test]
fn districts_and_call_areas_add_points_and_multiply_nothing() {
    let top = Entry::new("RSGB First 160 Meter Contest", "England", "1 NL");
    assert_eq!(
        top.scores(&[
            (("G4ABC", "England", "160M", "CW", "3 NG"), Ok(2)),
            // The same district and country again bring no bonus.
            (("G4ABC", "England", "160M", "SSB", "4 NG"), Ok(2)),
            (("F5ABC", "France", "160M", "CW", "2"), Ok(2)),
            (("F5ABD", "France", "160M", "CW", "2"), Ok(2)),
            (("G4ABD", "England", "160M", "CW", "4 QQ"), Err("district")),
        ]),
        (10, 0, 20)
    );
    let name = "RSGB Commonwealth Contest";
    let own = "Commonwealth call areas";
    let england = Entry::new(name, "England", "1").signing("G4XYZ");
    assert_eq!(
        england.scores(&[
            (("VE3ABC", "Canada", "20M", "CW", "3"), Ok(10)),
            (("VA3ABC", "Canada", "20M", "CW", "4"), Ok(10)),
            (("VE3ABD", "Canada", "20M", "CW", "5"), Ok(10)),
            // The fourth contact with an area has no bonus.
            (("VE3ABX", "Canada", "20M", "CW", "6"), Ok(10)),
            (("VO1ABC", "Canada", "20M", "CW", "6"), Ok(10)),
            (("VE1ABC", "Canada", "20M", "CW", "6"), Ok(10)),
            (("GM4ABC", "Scotland", "20M", "CW", "6"), Err(own)),
            (("G5ABC", "England", "20M", "CW", "6 HQ"), Ok(5)),
            (("F5ABC", "France", "20M", "CW", "6"), Err(own)),
        ]),
        (65, 0, 65 + 6 * 20)
    );
    let ontario = Entry::new(name, "Canada", "1").signing("VE3XYZ");
    assert_eq!(
        ontario.scores(&[
            (("VA3ABC", "Canada", "20M", "CW", "3"), Err(own)),
            (("VE7ABC", "Canada", "20M", "CW", "3"), Ok(5)),
            (("VY2ABC", "Canada", "20M", "CW", "3"), Ok(5)),
            (("GM4ABC", "Shetland", "20M", "CW", "6"), Ok(10)),
        ]),
        (20, 0, 80)
    );
}

#[test]
fn field_days_pay_for_portable_stations() {
    let name = "RSGB National Field Day, CW";
    let away = Entry::new(name, "England", "1").signing("G4XYZ/P");
    assert_eq!(
        away.scores(&[
            (("DL1ABC/P", "Germany", "160M", "CW", "3"), Ok(8)),
            (("G4ABC", "England", "160M", "CW", "3"), Ok(4)),
            (("K1ABC", "US", "20M", "CW", "3"), Ok(3)),
            (("K1ABD/M", "US", "20M", "CW", "3"), Ok(6)),
        ]),
        (21, 3, 63)
    );
    let fixed = Entry::new(name, "England", "1").signing("G4XYZ");
    assert_eq!(
        fixed.scores(&[
            (("DL1ABC/P", "Germany", "160M", "CW", "3"), Ok(8)),
            // A fixed station brings its country alone.
            (("G4ABC", "England", "160M", "CW", "3"), Ok(0)),
            (("K1ABC", "US", "20M", "CW", "3"), Ok(0)),
        ]),
        (8, 3, 24)
    );
    let qrp = Entry::new("RSGB International QRP Contest", "England", "1 5W").at("1330");
    assert_eq!(
        qrp.scores(&[
            (("DL1ABC/P", "Germany", "40M", "CW", "3 5W"), Ok(15)),
            (("DL1ABD", "Germany", "40M", "CW", "3 1W5"), Ok(10)),
            (("DL1ABX", "Germany", "40M", "CW", "3 10W"), Ok(10)),
            (("DL1ABX", "Germany", "40M", "SSB", "3 QRO"), Ok(5)),
            (("DL1ABW", "Germany", "40M", "SSB", "3"), Ok(5)),
            (("DL1ABV", "Germany", "40M", "SSB", "3 100W"), Err("power")),
        ]),
        (50, 0, 50)
    );
}

#[test]
fn island_groups_count_however_they_are_typed() {
    let name = "RSGB Islands on the Air Contest (IOTA)";
    let world = Entry::new(name, "Germany", "1");
    assert_eq!(
        world.scores(&[
            (("G4ABC", "England", "20M", "CW", "EU5"), Ok(15)),
            (("G4ABD", "England", "20M", "CW", "EU-005"), Ok(15)),
            (("G4ABC", "England", "20M", "SSB", "EU005"), Ok(15)),
            (("F5ABC", "France", "20M", "SSB", "17"), Ok(2)),
            (("F5ABD", "France", "20M", "SSB", "EU"), Err("island")),
        ]),
        (49, 2, 98)
    );
    let island = Entry::new(name, "England", "EU-005").signing("G4XYZ");
    assert_eq!(
        island.scores(&[
            (("G4ABC", "England", "20M", "CW", "EU5"), Ok(5)),
            (("F5ABC", "France", "20M", "CW", "17"), Ok(5)),
            (("EI2ABC", "England", "20M", "CW", "EU115"), Ok(15)),
        ]),
        (25, 2, 50)
    );
    let logged = world.qso(("G4ABC", "England", "20M", "CW", "eu5"));
    let written = contest(name).for_cabrillo(&[logged]);
    assert_eq!(written[0].srx.as_deref(), Some("EU-005"));
}

#[test]
fn ft4_the_eclipse_and_the_rolo() {
    let ft4 = Entry::new("RSGB FT4 International Contest", "England", "");
    assert_eq!(
        ft4.scores(&[
            (("K1ABC", "US", "20M", "FT4", ""), Ok(3)),
            (("DL1ABC", "Germany", "20M", "FT4", ""), Ok(1)),
            (("DL1ABC", "Germany", "40M", "FT4", ""), Ok(1)),
            (("DL1ABD", "Germany", "40M", "FT8", ""), Err("FT8")),
        ]),
        (5, 3, 15)
    );
    let eclipse = Entry::new("RSGB Eclipse CW Contest", "England", "1");
    assert_eq!(
        eclipse.scores(&[
            (("K1ABC", "US", "80M", "CW", "3"), Ok(3)),
            (("G4ABC", "England", "80M", "CW", "3"), Ok(1)),
        ]),
        (4, 2, 8)
    );
    let rolo = Entry::new("RSGB RoLo Contest, CW", "England", "IO91WM");
    assert_eq!(
        rolo.scores(&[
            (("G4ABC", "England", "80M", "CW", "IO83AA"), Ok(10)),
            (("G4ABD", "England", "80M", "CW", "3"), Err("grid square")),
        ]),
        (20, 0, 20)
    );
}

#[test]
fn points_by_the_number_the_other_station_sends() {
    let new_year = Entry::new("Old New Year Contest", "Germany", "95").at("0600");
    assert_eq!(
        new_year.scores(&[
            (("UA4ABC", "Russia", "20M", "CW", "87"), Ok(87)),
            (("UA4ABC", "Russia", "20M", "SSB", "87"), Ok(87)),
            // A winner of the year before counts twice.
            (("UA4M", "Russia", "20M", "SSB", "100"), Ok(200)),
            (("K1ABD", "US", "30M", "CW", "87"), Err("not a band")),
        ]),
        (374, 0, 374)
    );
    let silent = new_year.qso(("K1ABC", "US", "20M", "SSB", ""));
    let said = new_year.session().check(&silent).not_counted;
    assert!(said.unwrap().contains("needs the number"));
    let popov = Entry::new("A. S. Popov Memorial Contest", "Germany", "30");
    assert_eq!(
        popov.scores(&[(("UA4ABC", "Russia", "20M", "CW", "42"), Ok(42))]),
        (42, 0, 42)
    );
}

#[test]
fn makrothen_scores_the_sponsors_example() {
    // CM87 to EL49 is 3084 km: 3084 points, 4626 on 40 m and 6168 on 80 m.
    let entry = Entry::new("Makrothen Contest", "US", "CM87").at("0100");
    let contact = |band| ("K5ABC", "US", band, "RTTY", "EL49");
    assert_eq!(
        entry.scores(&[
            (contact("20M"), Ok(3084)),
            (contact("40M"), Ok(4626)),
            (contact("80M"), Ok(6168)),
            (contact("80M"), Err("dupe")),
            (("K6ABC", "US", "80M", "RTTY", "CM87"), Ok(100)),
        ]),
        (13978, 0, 13978)
    );
    // The first of the three periods ends at 0800 on Saturday.
    let rest = Entry::new("Makrothen Contest", "US", "CM87").at("0800");
    rest.scores(&[(contact("20M"), Err("pauses"))]);
}

#[test]
fn the_pro_contests_count_prefixes_abroad() {
    for (name, mode) in [
        ("Pro CW Contest (PCC)", "CW"),
        ("Pro SSB Contest (PSC)", "SSB"),
    ] {
        let entry = Entry::new(name, "Germany", "1");
        assert_eq!(
            entry.scores(&[
                (("DL1ABC", "Germany", "20M", mode, "3"), Ok(1)),
                (("K1ABC", "US", "20M", mode, "3"), Ok(2)),
                (("K1ABD", "US", "20M", mode, "3"), Ok(2)),
                (("K1ABC", "US", "40M", mode, "3"), Ok(2)),
            ]),
            (7, 2, 14),
            "{name}"
        );
    }
    // Three digital modes on a band, and each prefix once on it.
    let digi = Entry::new("Pro Digi Contest (PDC)", "Germany", "1");
    let contact = |mode| ("K1ABC", "US", "20M", mode, "3");
    let mut session = digi.session();
    for (mode, submode) in [
        ("RTTY", None),
        ("PSK", Some("PSK63")),
        ("MFSK", Some("FT4")),
    ] {
        let mut qso = digi.qso(contact(mode));
        qso.submode = submode.map(str::to_string);
        assert_eq!(session.log(qso.clone()).points, 2, "{mode}");
        assert!(session.check(&qso).dupe, "{mode}");
    }
    let score = session.score();
    assert_eq!((score.points, score.multipliers, score.total), (6, 1, 6));
}

#[test]
fn indian_states_and_russian_oblasts() {
    let abroad = Entry::new("ARSI VU-DX Contest", "Germany", "1");
    assert_eq!(
        abroad.scores(&[
            (("VU2ABC", "India", "20M", "CW", "KA"), Ok(3)),
            (("VU2ABC", "India", "20M", "SSB", "KA"), Ok(3)),
            (("VU2ABD", "India", "20M", "SSB", "KA"), Ok(3)),
            (("K1ABC", "US", "20M", "SSB", "5"), Err("only Indian")),
        ]),
        (9, 2, 18)
    );
    let india = Entry::new("ARSI VU-DX Contest", "India", "KA");
    assert_eq!(
        india.scores(&[
            (("VU2ABC", "India", "20M", "CW", "DL"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "5"), Ok(3)),
        ]),
        (4, 2, 8)
    );
    let many = Entry::new("Russian WW MultiMode Contest", "Germany", "1");
    assert_eq!(
        many.scores(&[
            (("UA3ABC", "Russia", "20M", "CW", "MA"), Ok(3)),
            (("UA3ABC", "Russia", "20M", "SSB", "MA"), Ok(3)),
            (("UA9ABC", "Asiatic Russia", "40M", "CW", "CB"), Ok(10)),
            (("DL1ABC", "Germany", "80M", "RTTY", "7"), Ok(2)),
            (("DL1ABC", "Germany", "80M", "FT8", "7"), Err("FT8")),
        ]),
        (18, 7, 126)
    );
    let digital = Entry::new("Russian WW Digital Contest", "Germany", "1");
    assert_eq!(
        digital.scores(&[
            (("DL1ABC/QRP", "Germany", "20M", "RTTY", "7"), Ok(5)),
            (("DL1ABD/QRP", "Germany", "80M", "RTTY", "7"), Ok(10)),
            (("DL1ABC/P", "Germany", "20M", "RTTY", "7"), Ok(1)),
        ]),
        (16, 2, 32)
    );
    let rtty = Entry::new("Russian WW RTTY Contest", "Germany", "1");
    assert_eq!(
        rtty.scores(&[
            (("UA9ABC", "Asiatic Russia", "20M", "RTTY", "CB"), Ok(10)),
            (("UA9ABD", "Asiatic Russia", "20M", "RTTY", "SV"), Ok(10)),
            (("DL1ABC", "Germany", "20M", "RTTY", "7"), Ok(2)),
            (("F5ABC", "France", "20M", "RTTY", "7"), Ok(3)),
            (("K1ABC/MM", "sea", "20M", "RTTY", "7"), Ok(5)),
        ]),
        (30, 5, 150)
    );
    let siberia = Entry::new("Russian WW RTTY Contest", "Asiatic Russia", "CB");
    assert_eq!(
        siberia.scores(&[
            (("UA9ABC", "Asiatic Russia", "20M", "RTTY", "SV"), Ok(2)),
            (("UA3ABC", "Russia", "20M", "RTTY", "MA"), Ok(5)),
        ]),
        (7, 4, 28)
    );
    // Each speed of PSK is a mode of its own, but an oblast counts by band.
    let psk = Entry::new("Russian WW PSK Contest", "Germany", "1");
    let mut session = psk.session();
    for speed in ["PSK31", "PSK63", "PSK125"] {
        let mut qso = psk.qso(("UA3ABC", "Russia", "20M", "PSK", "MA"));
        qso.submode = Some(speed.into());
        assert_eq!(session.log(qso).points, 3, "{speed}");
    }
    let score = session.score();
    assert_eq!((score.points, score.multipliers, score.total), (9, 2, 18));
}

#[test]
fn the_cup_of_moscow_counts_again_in_each_round() {
    let world = Entry::new("R3A Cup Digi (MSK Time Cup)", "Germany", "1").at("1710");
    assert_eq!(
        world.scores(&[
            (("R3ABC", "Russia", "80M", "RTTY", "LF"), Ok(5)),
            (("R3ABC", "Russia", "80M", "RTTY", "LF"), Err("dupe")),
            (("R3DXX", "Russia", "80M", "RTTY", "MO54"), Ok(1)),
            (("K1ABC", "US", "40M", "RTTY", "9"), Ok(1)),
        ]),
        (7, 2, 14)
    );
    let mut session = world.session();
    session.log(world.qso(("R3ABC", "Russia", "80M", "RTTY", "LF")));
    let later = Entry::new("R3A Cup Digi (MSK Time Cup)", "Germany", "1").at("1810");
    let again = session.check(&later.qso(("R3ABC", "Russia", "80M", "RTTY", "LF")));
    assert_eq!((again.dupe, again.new_multiplier), (false, false));
    let moscow = Entry::new("R3A Cup Digi (MSK Time Cup)", "Russia", "AK");
    assert_eq!(
        moscow.scores(&[
            (("R3ABC", "Russia", "80M", "RTTY", "LF"), Ok(1)),
            (("K1ABC", "US", "40M", "RTTY", "9"), Ok(5)),
        ]),
        (6, 1, 6)
    );
}

#[test]
fn members_ladies_and_rivers() {
    let rcc = Entry::new("RCC Cup", "Germany", "28").at("0400");
    assert_eq!(
        rcc.scores(&[
            (("UA3ABC", "Russia", "20M", "CW", "RCC23"), Ok(10)),
            (("UA3ABC", "Russia", "20M", "SSB", "RCC23"), Ok(10)),
            (("UA3ABD", "Russia", "20M", "CW", "29"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "8"), Ok(5)),
        ]),
        (28, 3, 84)
    );
    let ladies = Entry::new("Russian YL/OM Contest", "Germany", "73");
    assert_eq!(
        ladies.scores(&[
            (("UA3ABC", "Russia", "20M", "CW", "88"), Ok(5)),
            (("UA3ABC", "Russia", "20M", "SSB", "88"), Ok(5)),
            (("UA3ABD", "Russia", "20M", "CW", "73"), Ok(1)),
            (("UA3ABE", "Russia", "20M", "CW", "5"), Err("88 or 73")),
        ]),
        (12, 2, 24)
    );
    let tisza = Entry::new("Tisza Cup", "Germany", "14");
    assert_eq!(
        tisza.scores(&[
            (("HA1ABC", "Hungary", "20M", "CW", "15"), Ok(10)),
            (("HA1ABD", "Hungary", "20M", "CW", "15"), Ok(10)),
            (("F5ABC", "France", "20M", "CW", "14"), Ok(2)),
            (("SM5ABC", "Bulgaria", "20M", "CW", "20"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "5"), Ok(5)),
            (("K1ABC/MM", "sea", "20M", "CW", "14"), Ok(3)),
        ]),
        (33, 5, 165)
    );
    let river = Entry::new("Tisza Cup", "Ukraine", "16");
    assert_eq!(
        river.scores(&[
            (("HA1ABC", "Hungary", "20M", "CW", "15"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "5"), Ok(5)),
        ]),
        (6, 3, 18)
    );
}

#[test]
fn bogor_and_the_marconi_memorial() {
    let bogor = Entry::new("Bogor Old and New Contest", "Indonesia", "35");
    assert_eq!(
        bogor.scores(&[
            (("7E1A", "Indonesia", "40M", "SSB", "40"), Ok(11)),
            (("YB1ABC", "Indonesia", "40M", "SSB", "00"), Ok(1)),
            (("VK2ABC", "Australia", "40M", "SSB", "35"), Ok(3)),
            (("K1ABC", "US", "10M", "SSB", "35"), Ok(5)),
            (("K1ABC", "US", "20M", "SSB", "35"), Err("not a band")),
        ]),
        (20, 4, 80)
    );
    assert_eq!(bogor.contest.cabrillo_name(), "Bogor Old and New Contest");
    let marconi = Entry::new("Marconi Memorial Contest HF", "Germany", "1");
    assert_eq!(
        marconi.scores(&[
            (("K1ABC", "US", "20M", "CW", "3"), Ok(1)),
            (("K1ABD", "US", "20M", "CW", "3"), Ok(1)),
            (("GM4ABC/P", "Shetland", "20M", "CW", "3"), Ok(1)),
            (("K1ABD", "US", "20M", "SSB", "3"), Err("does not count")),
        ]),
        (3, 2, 6)
    );
}

#[test]
fn telegraphy_clubs_give_points_by_member() {
    let ntc = Entry::new("NTC QSO Party", "Germany", "ANNA NM");
    let contacts = [
        ("PI4NTC", "Netherlands", "40M", "CW", "BEN 200"),
        ("PA3ABC", "Netherlands", "40M", "CW", "BEN 201"),
        ("PA3ABD", "Netherlands", "40M", "CW", "BEN NM"),
        ("DL1ABC", "Germany", "40M", "CW", "BEN NM"),
        ("DL1ABD", "Germany", "40M", "CW", "BEN 7"),
    ];
    // The bonus of February, April, June and October.
    for (month, expected) in [
        ("01", [3, 2, 1, 1, 2]),
        ("02", [4, 3, 2, 1, 2]),
        ("04", [3, 2, 1, 2, 3]),
        ("06", [3, 2, 6, 6, 2]),
        ("10", [3, 2, 1, 2, 3]),
    ] {
        let mut session = ntc.session();
        for (contact, points) in contacts.iter().zip(expected) {
            let mut qso = ntc.qso(*contact);
            qso.qso_date = UtcDate::parse_adif(&format!("2027{month}21")).unwrap();
            assert_eq!(session.log(qso).points, points, "{month} {contact:?}");
        }
    }
    let party = Entry::new("NTC Anniversary Party", "Germany", "ANNA NM");
    let mut session = party.session();
    for (contact, points) in contacts.iter().zip([15, 9, 1, 1, 6]) {
        assert_eq!(session.log(party.qso(*contact)).points, points);
    }
    let friends = Entry::new("AGCW-NTC Friendship QSO Party", "Germany", "ANNA NM");
    assert_eq!(
        friends.scores(&[
            (("PI4NTC", "Netherlands", "40M", "CW", "BEN NTC200"), Ok(10)),
            (
                ("PA3ABC", "Netherlands", "40M", "CW", "BEN AGCW12/NTC3"),
                Ok(8)
            ),
            (("DL1ABC", "Germany", "40M", "CW", "BEN AGCW1234"), Ok(4)),
            (("DL1ABC", "Germany", "80M", "CW", "BEN NM"), Ok(2)),
            (
                ("DL1ABC", "Germany", "20M", "CW", "BEN NM"),
                Err("not a band")
            ),
        ]),
        (24, 0, 24)
    );
    let memorial = Entry::new("HA3NS Sprint Memorial Contest", "Germany", "NM");
    let sprint = memorial.at("1929");
    sprint.scores(&[
        (("HA3ABC", "Hungary", "40M", "CW", "124"), Ok(1)),
        (("HA3ABC", "Hungary", "80M", "CW", "124"), Err("1930")),
    ]);
}

#[test]
fn afield_riachuelo_and_the_field_days_of_region_one() {
    let mut afield = Entry::new("QRP Afield", "US", "MA 5W");
    afield.power = Some("5 watts or less, field or mobile");
    assert_eq!(
        afield.scores(&[
            (("K1ABC", "US", "20M", "CW", "CT 123"), Ok(1)),
            (("K1ABC", "US", "20M", "SSB", "CT 123"), Ok(1)),
            (("DL1ABC", "Germany", "20M", "CW", "DL 100W"), Ok(1)),
        ]),
        (3, 2, 60)
    );
    let riachuelo = Entry::new("Riachuelo Naval Battle Contest (CBNR)", "Brazil", "RJ");
    assert_eq!(
        riachuelo.scores(&[
            (("PY1BJN", "Brazil", "20M", "CW", "MIL"), Ok(10)),
            (("PY2ABC", "Brazil", "20M", "CW", "SP"), Ok(2)),
            (("PY2ABC", "Brazil", "20M", "SSB", "SP"), Ok(2)),
            (("PY2ABD", "Brazil", "20M", "SSB", "YL"), Ok(6)),
            (("PY2ABE", "Brazil", "20M", "SSB", "MIL"), Ok(8)),
            (("PY2ABF", "Brazil", "20M", "SSB", "QRP"), Ok(3)),
            (
                ("PY0FABC", "Fernando de Noronha", "20M", "SSB", "QRP"),
                Ok(3)
            ),
        ]),
        (34, 2, 68)
    );
    for (name, mode) in [("CW", "CW"), ("SSB", "SSB")] {
        let name = format!("IARU Region 1 Field Day, {name}");
        let contacts = [
            ("DL1ABC/P", "Germany", "160M", mode, "3"),
            ("G4ABC", "England", "20M", mode, "0"),
            ("K1ABC", "US", "20M", mode, "3"),
            ("K1ABD/P", "US", "20M", mode, "3"),
        ];
        let worth = |points: [u32; 4]| -> Vec<_> {
            let each = contacts.into_iter().zip(points);
            each.map(|(c, p)| (c, Ok(p))).collect()
        };
        let field = Entry::new(&name, "Germany", "1").signing("DL0XYZ/P");
        assert_eq!(field.scores(&worth([4, 2, 3, 6])), (15, 3, 45));
        let fixed = Entry::new(&name, "Germany", "1").signing("DL0XYZ");
        assert_eq!(fixed.scores(&worth([4, 0, 0, 6])).0, 10);
    }
}

#[test]
fn the_cups_of_russia_score_by_steps_of_distance() {
    for (name, mode) in [("Cup of Russia, SSB", "SSB"), ("Cup of Russia, CW", "CW")] {
        let entry = Entry::new(name, "Russia", "1 KO85").at("1300");
        let contacts: [(Contact, Result<u32, &str>); 7] = [
            (("UA1ABC", "Russia", "80M", mode, "1 KO59"), Ok(35)),
            (("UA9ABC", "Asiatic Russia", "80M", mode, "7 NO15"), Ok(38)),
            (("UA9ABD", "Asiatic Russia", "40M", mode, "8 NO66"), Ok(42)),
            (("UA9ABE", "Asiatic Russia", "40M", mode, "9 OO33"), Ok(47)),
            (("UA9ABF", "Asiatic Russia", "20M", mode, "10 QO59"), Ok(52)),
            (("UA9ABG", "Asiatic Russia", "20M", mode, "11 PN68"), Ok(57)),
            (
                ("UA9ABG", "Asiatic Russia", "20M", mode, "12 PN68"),
                Err("dupe"),
            ),
        ];
        // Six fields on the bands they were worked, 100 points each.
        let (points, _, total) = entry.scores(&contacts);
        assert_eq!((points, total), (271, 871), "{name}");
        // The second round is on the Sunday, and takes everyone again.
        let mut session = entry.session();
        let mut sunday = entry.qso(contacts[0].0);
        session.log(sunday.clone());
        sunday.time_on = UtcTime::parse_adif("0200").unwrap();
        sunday.qso_date = UtcDate::parse_adif("20270103").unwrap();
        assert!(session.log(sunday.clone()).not_counted.is_some(), "a pause");
        sunday.time_on = UtcTime::parse_adif("0400").unwrap();
        let seen = session.log(sunday);
        assert_eq!(
            (seen.points, seen.dupe, seen.new_multiplier),
            (35, false, false)
        );
    }
}

#[test]
fn the_real_time_contest_scores_by_distance_and_squares() {
    // FN36 to DM18 is 3664.72 km in the sponsor's example.
    let entry = Entry::new("Real Time Contest (RTC)", "Canada", "1 FN36");
    assert_eq!(
        entry.scores(&[
            (("K9ABC", "US", "20M", "CW", "1 DM18"), Ok(2)),
            (("K9ABC", "US", "20M", "SSB", "2 DM18"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "3 FN42"), Ok(1)),
            (("DL1ABC", "Germany", "20M", "CW", "4 JO62"), Ok(3)),
            (("JA1ABC", "Japan", "20M", "CW", "5 PM95"), Ok(4)),
            (("K9ABC", "US", "40M", "CW", "6 DM18"), Ok(2)),
        ]),
        (14, 5, 70)
    );
}

#[test]
fn club_members_multiply_in_the_marconi_club_day() {
    let entry = Entry::new("Marconi Club QSO Party Day", "Germany", "1");
    assert_eq!(
        entry.scores(&[
            (("F5ABD", "France", "40M", "CW", "MC260"), Ok(5)),
            (("F5ABD", "France", "80M", "CW", "MC260"), Ok(5)),
            (("F5ABE", "France", "40M", "CW", "MC123"), Ok(5)),
            (("F5ABC", "France", "40M", "CW", "17"), Ok(1)),
        ]),
        (16, 3, 48)
    );
}

#[test]
fn districts_of_the_far_east_bring_four_points_a_band() {
    let entry = Entry::new(
        "Eastern Siberia and Far East HF Contest",
        "Asiatic Russia",
        "KT49 1",
    );
    let first = ("UA0ABC", "Asiatic Russia", "80M", "SSB", "HK06 1");
    let (points, _, total) = entry.scores(&[
        (first, Ok(1)),
        (("UA0ABC", "Asiatic Russia", "80M", "CW", "HK06 2"), Ok(1)),
        (("UA0ABC", "Asiatic Russia", "40M", "CW", "HK06 3"), Ok(1)),
        (("UA0ABD", "Asiatic Russia", "40M", "CW", "BU22 4"), Ok(1)),
    ]);
    assert_eq!((points, total), (4, 16));
}

#[test]
fn an_ft8_activity_evening_counts_a_station_once_in_either_mode() {
    let entry = Entry::new("VHF/UHF FT8 Activity, 2 m", "Romania", "KN15");
    let mut session = entry.session();
    for (call, mode, submode, grid, dupe) in [
        ("YO2ABC", "FT8", None, "KN05", false),
        ("YO2ABC", "MFSK", Some("FT4"), "KN05", true),
        ("YO2ABD", "MFSK", Some("FT4"), "KN05", false),
        ("HA5ABC", "FT8", None, "JN97", false),
    ] {
        let mut qso = entry.qso((call, "Romania", "2M", mode, grid));
        qso.submode = submode.map(str::to_string);
        let seen = session.log(qso);
        assert_eq!((seen.dupe, seen.not_counted), (dupe, None), "{call} {mode}");
    }
    let score = session.score();
    assert_eq!((score.points, score.multipliers, score.total), (3, 2, 6));
    // Any digital mode counts on 23 cm.
    let entry = Entry::new("VHF/UHF FT8 Activity, 23 cm", "Romania", "KN15");
    let contact = ("YO2ABC", "Romania", "23CM", "Q65", "KN05");
    assert_eq!(entry.scores(&[(contact, Ok(1))]), (1, 1, 1));
}

#[test]
fn bumblebees_multiply_by_three() {
    let entry = Entry::new("Flight of the Bumblebees", "US", "CT 5W");
    assert_eq!(
        entry.scores(&[
            (("K1ABC/BB", "US", "20M", "CW", "MA 12"), Ok(1)),
            (("K1ABC/BB", "US", "40M", "CW", "MA 12"), Ok(1)),
            (("K1ABD", "US", "40M", "CW", "NH 5W"), Ok(1)),
        ]),
        (3, 6, 18)
    );
    // Without a Bumblebee their number is taken as one.
    let none = [(("K1ABD", "US", "40M", "CW", "NH 5W"), Ok(1))];
    assert_eq!(entry.scores(&none).2, 3);
}

#[test]
fn the_microwave_sprint_adds_up_kilometres() {
    let entry = Entry::new("902 MHz and Up Microwave Sprint", "US", "FN31PR");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "33CM", "SSB", "FN31PR"), Ok(1)),
            (("K1ABC", "US", "23CM", "CW", "FN31PR"), Ok(1)),
            (("K1ABC", "US", "33CM", "CW", "FN31PR"), Err("dupe")),
            // A rover is new from the next square.
            (("K1ABC/R", "US", "33CM", "SSB", "FN42AA"), Ok(70)),
        ]),
        (72, 0, 72)
    );
}

#[test]
fn a_region_1_vhf_contest_counts_kilometres_once_a_call() {
    // 432.5 km at 111.2 km a degree, cut to 432, and one more.
    let entry = Entry::new("IARU Region 1 145 MHz Contest", "England", "1 IO91WM");
    assert_eq!(
        entry.scores(&[
            (("DL5ABC", "Germany", "2M", "SSB", "7 JO31AA"), Ok(433)),
            (("DL5ABC/P", "Germany", "2M", "CW", "8 JO31AA"), Err("dupe")),
            (("F5ABC", "France", "2M", "FM", "001 IO91WM"), Ok(1)),
            (("F5ABD", "France", "2M", "FT8", "2 JN18"), Err("FT8")),
            (("F5ABD", "France", "70CM", "CW", "2 JN18AA"), Err("70cm")),
        ]),
        (434, 0, 434)
    );
    let up = "IARU Region 1 UHF and Microwave Contest";
    let entry = Entry::new(up, "England", "1 IO91WM");
    assert_eq!(
        entry.scores(&[
            (("F5ABC", "France", "3CM", "SSB", "1 IO91WM"), Ok(1)),
            (("F5ABC", "France", "6MM", "SSB", "1 IO91WM"), Ok(2)),
            (("F5ABC", "France", "2MM", "SSB", "1 IO91WM"), Ok(8)),
        ]),
        (11, 0, 11)
    );
    let entry = Entry::new("IARU Region 1 50 MHz MGM Contest", "England", "IO91");
    assert_eq!(
        entry.scores(&[
            (("G3ABC", "England", "6M", "FT8", "IO91"), Ok(50)),
            (("F5ABC", "France", "6M", "FT8", "JN18"), Ok(440)),
            (("F5ABD", "France", "6M", "FT8", "JN18"), Ok(440)),
        ]),
        (930, 2, 1860)
    );
}

#[test]
fn an_agcw_vhf_evening_has_an_hour_for_70_cm() {
    let entry = Entry::new("AGCW VHF/UHF Contest", "Germany", "1 A JO31AA").at("1650");
    let mut session = entry.session();
    let two = session.log(entry.qso(("DL5ABC", "Germany", "2M", "CW", "001 B JO31AA")));
    assert_eq!((two.points, two.not_counted), (1, None));
    let seventy = ("DL5ABC", "Germany", "70CM", "CW", "001 B JO31AA");
    assert!(session.log(entry.qso(seventy)).not_counted.is_some());
    let mut later = entry.qso(seventy);
    later.time_on = UtcTime::parse_adif("1710").unwrap();
    assert_eq!(session.log(later).points, 1);
}

#[test]
fn an_rsgb_activity_contest_adds_a_bonus_for_each_square() {
    let entry = Entry::new("RSGB UK Activity Contest, 144 MHz", "England", "001 IO91WM");
    let both = "must be in the UK";
    assert_eq!(
        entry.scores(&[
            (("G3ABC", "England", "2M", "SSB", "001 IO91WM"), Ok(1)),
            (
                ("GW3ABC/P", "Scotland", "2M", "SSB", "9 IO85AA"),
                Err("dupe")
            ),
            (("GM4ABC", "Scotland", "2M", "SSB", "002 IO91WN"), Ok(5)),
            (("F5ABC", "France", "2M", "JT6M", "003 IO91WM"), Ok(1)),
        ]),
        (7, 0, 507)
    );
    let french = Entry::new("RSGB UK Activity Contest, 144 MHz", "France", "1 JN18AA");
    let abroad = ("F5ABC", "France", "2M", "SSB", "001 JN18AA");
    assert_eq!(french.scores(&[(abroad, Err(both))]).2, 0);
}

#[test]
fn rsgb_postcodes_count_as_often_as_their_colour_says() {
    let entry = Entry::new("RSGB 70 MHz Trophy", "England", "001 IO91WM EN");
    let at = "4M";
    // One country, one square, the postcode and then two more of Aberdeen.
    assert_eq!(
        entry
            .scores(&[
                (("GM3ABC", "Scotland", at, "SSB", "1 IO91WM AB"), Ok(1)),
                (("GM3ABD", "Scotland", at, "SSB", "1 IO91WM AB"), Ok(1)),
                (("GM3ABE", "Scotland", at, "SSB", "1 IO91WM AB"), Ok(1)),
                (("GM3ABF", "Scotland", at, "SSB", "1 IO91WM AB"), Ok(1)),
            ])
            .2,
        4 + 200 + 200 + 3 * 200
    );
    assert_eq!(
        entry
            .scores(&[
                (("G3ABC", "England", at, "SSB", "1 IO91WM EN"), Ok(1)),
                (("G3ABD", "England", at, "SSB", "1 IO91WM EN"), Ok(1)),
                (("F5ABC", "France", at, "SSB", "1 IO91WM"), Ok(1)),
            ])
            .2,
        3 + 2 * 200 + 200 + 200
    );
    let trophy = Entry::new("RSGB 50 MHz Trophy", "England", "001 IO91WM");
    assert_eq!(
        trophy.scores(&[
            (("G3ABC", "England", "6M", "SSB", "1 IO91WM"), Ok(1)),
            (("F5ABC", "France", "6M", "SSB", "1 IO91WM"), Ok(1)),
        ]),
        (2, 3, 6)
    );
}

#[test]
fn field_day_has_hours_of_its_own_for_six_and_four_metres() {
    let entry = Entry::new("RSGB VHF National Field Day", "England", "001 IO91WM").at("1944");
    let mut session = entry.session();
    for (band, counts) in [("6M", true), ("4M", false), ("2M", true), ("23CM", true)] {
        let seen = session.log(entry.qso(("G3ABC", "England", band, "SSB", "1 IO91WM")));
        assert_eq!(seen.not_counted.is_none(), counts, "{band}");
    }
}

#[test]
fn dutch_locators_multiply() {
    let name = "VRZA Nederlandse Locatorcontest";
    let entry = Entry::new(name, "Netherlands", "001 JO22MM");
    assert_eq!(
        entry.scores(&[
            (("PA3ABC", "Netherlands", "2M", "FM", "1 JO22MM"), Ok(1)),
            (("PA3ABD", "Netherlands", "2M", "FM", "1 JO22MN"), Ok(1)),
            (("PA3ABC", "Netherlands", "70CM", "FM", "2 JO22MM"), Ok(1)),
            (("DL5ABC", "Germany", "2M", "FM", "2 JO31AA"), Ok(1)),
        ]),
        (4, 3, 12)
    );
}

#[test]
fn a_spring_sprint_counts_a_station_once_more_on_digital() {
    let entry = Entry::new("Spring Sprint, 144 MHz", "US", "FN31");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "2M", "SSB", "FN42"), Ok(1)),
            (("K1ABC", "US", "2M", "FM", "FN42"), Err("dupe")),
            (("K1ABC", "US", "2M", "FT8", "FN42"), Ok(1)),
            (("K1ABC/R", "US", "2M", "SSB", "FN42"), Ok(1)),
            (("K1ABC/R", "US", "2M", "SSB", "FN43"), Ok(1)),
        ]),
        (4, 2, 8)
    );
}

#[test]
fn a_wia_field_day_works_a_station_again_after_two_hours() {
    // VK2ABC is 1 h 59 min later a repeat, and 2 h later new.
    let entry = Entry::new("WIA VHF-UHF Field Day", "Australia", "1 QF56OA");
    let mut session = entry.session();
    let mut log = |time: &str, received: &'static str| {
        let mut qso = entry.qso(("VK2ABC", "Australia", "70CM", "SSB", received));
        qso.time_on = UtcTime::parse_adif(time).unwrap();
        let seen = session.log(qso);
        (seen.dupe, seen.points)
    };
    let (dupe, points) = log("0100", "1 QF55AA");
    assert!(!dupe && points > 300);
    assert_eq!(log("0259", "2 QF55AA"), (true, 0));
    // Another square counts at once, and going back waits for the old one.
    assert!(!log("0230", "3 QF44AA").0);
    assert!(!log("0300", "4 QF55AA").0);
    // The same small square brings nothing.
    assert_eq!(log("0301", "5 QF56OA"), (false, 0));
}

#[test]
fn ages_bring_points_and_multiply_on_world_amateur_radio_day() {
    let name = "World Amateur Radio Day Contest, HF";
    let entry = Entry::new(name, "Hungary", "40").at("1605");
    assert_eq!(
        entry.scores(&[
            (("HA5ABC", "Hungary", "80M", "SSB", "27"), Ok(1)),
            (("HA5ABD", "Hungary", "80M", "SSB", "9"), Ok(5)),
            (("HA5ABE", "Hungary", "80M", "SSB", "09"), Ok(5)),
            (("HA5ABC", "Hungary", "80M", "CW", "27"), Ok(1)),
            (("HA5ABC", "Hungary", "80M", "CW", "27"), Err("dupe")),
        ]),
        (12, 3, 36)
    );
    let name = "World Amateur Radio Day Contest, VHF";
    let entry = Entry::new(name, "Hungary", "40 JN97DE").at("1735");
    let near = ("HA5ABC", "Hungary", "2M", "SSB", "85 JN97DE");
    assert_eq!(entry.scores(&[(near, Ok(500))]), (500, 1, 500));
}

#[test]
fn naval_stations_multiply_once() {
    let entry = Entry::new("International Naval Contest", "Germany", "001");
    assert_eq!(
        entry.scores(&[
            (("I1ABC", "France", "40M", "CW", "MI300"), Ok(10)),
            (("I1ABC", "France", "40M", "SSB", "MI300"), Ok(10)),
            (("I1ABC", "France", "20M", "CW", "MI300"), Ok(10)),
            (("PA3ABC", "Netherlands", "20M", "CW", "PN"), Ok(10)),
            (("F5ABC", "France", "20M", "CW", "042"), Ok(1)),
        ]),
        (41, 2, 82)
    );
    let none = [(("F5ABC", "France", "20M", "CW", "042"), Ok(1))];
    assert_eq!(entry.scores(&none).2, 1);
}

/// Contacts at times of their own: day, time, the contact and what it brings.
type Timed = (
    &'static str,
    &'static str,
    Contact,
    Result<u32, &'static str>,
);

/// As [`Entry::scores`], for contacts that are not all at one time.
fn scores_over_time(entry: &Entry, contacts: &[Timed]) -> (u64, usize, i64) {
    let mut session = entry.session();
    for (day, time, contact, expected) in contacts {
        let mut qso = entry.qso(*contact);
        qso.qso_date = UtcDate::parse_adif(day).unwrap();
        qso.time_on = UtcTime::parse_adif(time).unwrap();
        let seen = session.log(qso);
        let told = match (&seen.not_counted, &seen.exchange) {
            _ if seen.dupe => Err("dupe".to_string()),
            (Some(why), _) | (None, Some(why)) => Err(why.clone()),
            (None, None) => Ok(seen.points),
        };
        match (expected, &told) {
            (Err(part), Err(why)) => assert!(why.contains(part), "{day} {time} {contact:?}: {why}"),
            _ => assert_eq!(
                told,
                expected.map_err(str::to_string),
                "{day} {time} {contact:?}"
            ),
        }
    }
    let score = session.score();
    assert_eq!(score.unplaced, 0);
    (score.points, score.multipliers, score.total)
}

#[test]
fn finnish_contests_count_regions_other_than_your_own() {
    let entry = Entry::new("Finnish Christmas Contest, CW", "Finland", "001 PS");
    assert_eq!(
        entry.scores(&[
            (("OH1ABC", "Finland", "80M", "CW", "079 VA"), Ok(2)),
            (("OH1ABC", "Finland", "40M", "CW", "080 VA"), Ok(2)),
            (("OH7ABC", "Finland", "40M", "CW", "004 PS"), Ok(2)),
            (("OH1ABC", "Finland", "40M", "CW", "081 VA"), Err("dupe")),
            (
                ("OH2ABC", "Finland", "40M", "CW", "004 XX"),
                Err("Finnish region")
            ),
            (
                ("SM5ABC", "Sweden", "40M", "CW", "004 UU"),
                Err("only Finnish")
            ),
        ]),
        (8, 2, 16)
    );
    // The Easter contest adds 40 points for a region on each band.
    let entry = Entry::new("Finnish Easter Contest, RTTY", "Finland", "001 PS");
    let (day, call) = ("20270329", "OH1ABC");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (
                    day,
                    "1300",
                    (call, "Finland", "80M", "RTTY", "001 VA"),
                    Ok(10)
                ),
                (
                    day,
                    "1314",
                    (call, "Finland", "80M", "RTTY", "002 VA"),
                    Err("dupe")
                ),
                (
                    day,
                    "1315",
                    (call, "Finland", "80M", "RTTY", "003 VA"),
                    Ok(10)
                ),
                (
                    day,
                    "1316",
                    (call, "Finland", "40M", "RTTY", "004 VA"),
                    Ok(10)
                ),
            ]
        )
        .2,
        110
    );
}

#[test]
fn swedish_contests_follow_the_ssa() {
    let entry = Entry::new("SSA Christmas Contest", "Sweden", "001 BCDEF");
    assert_eq!(
        entry
            .scores(&[
                (("SM5ABC", "Sweden", "80M", "CW", "017 LUCIA"), Ok(2)),
                (("SM5ABC", "Sweden", "80M", "SSB", "018 GLOGG"), Ok(2)),
                (("SM5ABC", "Sweden", "80M", "SSB", "019 GRANS"), Err("dupe")),
            ])
            .2,
        4
    );
    let entry = Entry::new("SSA Swedish Monthly Test, CW", "Sweden", "001 JP75XX");
    assert_eq!(
        entry.scores(&[
            (("SK2ABC", "Sweden", "80M", "CW", "01 KP18LA"), Ok(2)),
            (("SK2ABD", "Sweden", "80M", "CW", "02 KP18AA"), Ok(2)),
            (("SK2ABC", "Sweden", "40M", "CW", "02 KP18LA"), Ok(2)),
        ]),
        (6, 2, 12)
    );
}

#[test]
fn nordic_activity_counts_started_kilometres_and_squares() {
    // 198.9, 195.0 and 1135.9 km from JO76JV. IM76 is beyond 2000 km.
    let entry = Entry::new("Nordic Activity Contest, 144 MHz", "Sweden", "JO76JV").at("1905");
    assert_eq!(
        entry
            .scores(&[
                (("SM7ABC", "Sweden", "2M", "SSB", "JO65MJ"), Ok(199)),
                (("SM7ABC/P", "Sweden", "2M", "CW", "JO65MJ"), Err("dupe")),
                (("OZ1ABC", "Denmark", "2M", "FT8", "JO66AA"), Ok(195)),
                (("G3ABC", "England", "2M", "SSB", "IO91WM"), Ok(1136)),
                (("EA7ABC", "Spain", "2M", "SSB", "IM76AA"), Ok(2000)),
            ])
            .2,
        199 + 195 + 1136 + 2000 + 4 * 500
    );
    let entry = Entry::new("Nordic Activity Contest, microwaves", "Sweden", "JO76JV");
    assert_eq!(
        entry
            .scores(&[
                (("SM7ABC", "Sweden", "13CM", "SSB", "JO65MJ"), Ok(199 * 4)),
                (("SM7ABC", "Sweden", "3CM", "SSB", "JO65MJ"), Ok(199 * 25)),
                (("SM7ABC", "Sweden", "4MM", "CW", "JO65MJ"), Ok(199 * 64)),
            ])
            .2,
        199 * 93 + 1500
    );
}

#[test]
fn ten_metres_changes_mode_each_hour_in_the_nordic_activity() {
    let entry = Entry::new("Nordic Activity Contest, 28 MHz", "Sweden", "JO76JV");
    let with = |mode| ("SM7ABC", "Sweden", "10M", mode, "JO65MJ");
    let not = Err("each hour has its own mode");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                // Winter time in January, summer time in July.
                ("20270107", "1759", with("CW"), not),
                ("20270107", "1800", with("CW"), Ok(199)),
                ("20270107", "1859", with("CW"), Err("dupe")),
                ("20270107", "1901", with("CW"), not),
                ("20270107", "1902", with("SSB"), Ok(199)),
                ("20270107", "2030", with("FM"), Ok(199)),
                ("20270107", "2130", with("FT8"), Ok(199)),
                ("20270701", "1701", with("CW"), Ok(199)),
                ("20270701", "2001", with("RTTY"), Ok(199)),
            ]
        )
        .2,
        6 * 199 + 6 * 500
    );
}

#[test]
fn danish_activity_lets_digital_modes_in_for_two_hours() {
    let entry = Entry::new("OZ Activity Contest, 144 MHz", "Denmark", "JO45XX");
    let from = |call, mode| (call, "Sweden", "2M", mode, "JO65MJ");
    let not = Err("digital modes count only in the last two hours");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                ("20270105", "1959", from("SM7ABC", "FT8"), not),
                ("20270105", "1959", from("SM7ABC", "SSB"), Ok(204)),
                ("20270105", "2000", from("SM7ABD", "FT8"), Ok(204)),
                ("20270706", "1859", from("SM7ABE", "FT8"), not),
                ("20270706", "1900", from("SM7ABE", "FT8"), Ok(204)),
                ("20270706", "1901", from("SM7ABF", "FM"), Err("FM")),
            ]
        )
        .2,
        3 * 204 + 500
    );
    let entry = Entry::new("OZ Activity Contest, 50 MHz", "Denmark", "JO45XX");
    let four = [(("SM7ABC", "Sweden", "6M", "FT8", "JO65"), Ok(198))];
    assert_eq!(entry.scores(&four).2, 698);
    let entry = Entry::new("OZ Activity Contest, microwaves", "Denmark", "JO45XX");
    let ten = [(("SM7ABC", "Sweden", "3CM", "CW", "JO65MJ"), Ok(204 * 5))];
    assert_eq!(entry.scores(&ten).2, 1520);
}

#[test]
fn irish_counties_multiply_on_80_metres() {
    let name = "IRTS 80 Meter Contest";
    let entry = Entry::new(name, "Ireland", "001 WIC");
    assert_eq!(
        entry.scores(&[
            (("EI2ABC", "Ireland", "80M", "SSB", "001 DUB"), Ok(4)),
            (("EI2ABC", "Ireland", "80M", "CW", "002 DUB"), Ok(8)),
            (
                ("GI3ABC", "Northern Ireland", "80M", "CW", "004 ANT"),
                Ok(8)
            ),
            (("G3ABC", "England", "80M", "SSB", "011"), Ok(1)),
            (("G3ABD", "England", "80M", "CW", "012"), Ok(2)),
        ]),
        (23, 3, 69)
    );
    let entry = Entry::new(name, "England", "001");
    assert_eq!(
        entry.scores(&[
            (("EI2ABC", "Ireland", "80M", "SSB", "001 DUB"), Ok(4)),
            (("F5ABC", "France", "80M", "SSB", "001"), Err("EI or GI")),
        ]),
        (4, 1, 4)
    );
}

#[test]
fn austrian_districts_bring_their_province_too() {
    let entry = Entry::new(
        "All Austrian Emergency Exercise, 80 and 40 m",
        "Austria",
        "AM",
    );
    let (day, call) = ("20270501", "OE6ABC");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (day, "0530", (call, "Austria", "80M", "SSB", "GC"), Ok(1)),
                (
                    day,
                    "0731",
                    (call, "Austria", "80M", "SSB", "GC"),
                    Err("dupe")
                ),
                (day, "0732", (call, "Austria", "80M", "CW", "GC"), Ok(1)),
                (day, "1430", (call, "Austria", "80M", "SSB", "GC"), Ok(1)),
                // Another district of Styria, and one of Vienna.
                (
                    day,
                    "1431",
                    ("OE6ABD", "Austria", "80M", "SSB", "LE"),
                    Ok(1)
                ),
                (
                    day,
                    "1432",
                    ("OE1ABC", "Austria", "80M", "SSB", "WC"),
                    Ok(1)
                ),
            ]
        ),
        (5, 7, 35)
    );
}

#[test]
fn lithuanian_squares_and_countries_multiply() {
    let entry = Entry::new("Worked All Lithuania Contest", "Lithuania", "E21");
    let day = "20270605";
    let mobile = |at| ("LY2ABC/M", "Lithuania", "80M", "SSB", at);
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (day, "0601", mobile("E21"), Ok(5)),
                (day, "0602", mobile("E21"), Err("dupe")),
                (day, "0603", mobile("F22"), Ok(5)),
                (day, "0701", mobile("F22"), Ok(5)),
                (
                    day,
                    "0702",
                    ("LY3ABC/P", "Lithuania", "80M", "CW", "A3"),
                    Ok(3)
                ),
                (day, "0703", ("YL3ABC", "Latvia", "80M", "CW", "DX"), Ok(1)),
                (
                    day,
                    "0704",
                    ("UA1ABC", "Russia", "80M", "CW", "DX"),
                    Err("Russia")
                ),
            ]
        ),
        (19, 5, 95)
    );
    let entry = Entry::new("Vytautas Magnus Contest", "Lithuania", "001 KO24AB");
    assert_eq!(
        entry.scores(&[
            (("LY2ABC", "Lithuania", "80M", "SSB", "001 KO24AC"), Ok(1)),
            (("LY2ABC", "Lithuania", "80M", "CW", "002 KO24AC"), Ok(1)),
            (("LY2ABC", "Lithuania", "2M", "FM", "003 KO24AC"), Ok(1)),
            (("LY2ABD", "Lithuania", "2M", "FM", "003 KO24AD"), Ok(1)),
        ]),
        (4, 3, 12)
    );
}

#[test]
fn norwegian_multipliers_count_on_each_band_in_each_period() {
    let entry = Entry::new("NRRL Telefonitest", "Norway", "001 SE");
    let with = |band, at| ("LA1ABC", "Norway", band, "SSB", at);
    let (sat, sun) = ("20271120", "20271121");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (sat, "1301", with("80M", "001 BU"), Ok(2)),
                (sat, "1459", with("80M", "002 BU"), Err("dupe")),
                (sat, "1430", with("40M", "003 BU"), Ok(2)),
                (sat, "1500", with("40M", "004 BU"), Err("")),
                (sun, "0700", with("80M", "005 BU"), Ok(2)),
                (sun, "1300", with("80M", "006 BU"), Ok(2)),
                // Your own district brings points alone.
                (
                    sun,
                    "1301",
                    ("LA2ABC", "Norway", "80M", "SSB", "001 SE"),
                    Ok(2)
                ),
            ]
        ),
        (10, 4, 40)
    );
    let entry = Entry::new("NRRL Winter Contest, CW", "Norway", "001 JO59");
    let with = |at| ("LA1ABC", "Norway", "80M", "CW", at);
    let (sat, sun) = ("20270313", "20270314");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (sat, "1301", with("001 JP50"), Ok(2)),
                (sun, "0901", with("002 JP50"), Ok(2)),
                (sun, "1301", with("003 JP50"), Ok(2)),
                (
                    sun,
                    "1302",
                    ("LA2ABC", "Norway", "80M", "CW", "009 JO59"),
                    Ok(2)
                ),
            ]
        ),
        (8, 3, 24)
    );
}

#[test]
fn spanish_contests_count_provinces_districts_and_municipalities() {
    let entry = Entry::new("Spanish National CW Contest", "Spain", "M").signing("EA4ABC");
    let (sat, sun) = ("20270717", "20270718");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (sat, "1201", ("EA7ABC", "Spain", "20M", "CW", "SE"), Ok(1)),
                (
                    sat,
                    "1301",
                    ("EA7ABC", "Spain", "20M", "CW", "SE"),
                    Err("dupe")
                ),
                (sun, "0501", ("EA7ABC", "Spain", "20M", "CW", "SE"), Ok(1)),
                // Your own province and district are no multipliers.
                (sun, "0502", ("EA4ABD", "Spain", "20M", "CW", "M"), Ok(1)),
                (sun, "0503", ("EA4URE", "Spain", "20M", "CW", "HQ"), Ok(1)),
                (sun, "0504", ("F5ABC", "France", "20M", "CW", "SU"), Ok(1)),
                (
                    sun,
                    "0505",
                    ("F5ABD", "France", "20M", "CW", "M"),
                    Err("only Spanish")
                ),
            ]
        ),
        (5, 4, 20)
    );
    let entry = Entry::new("Spanish Municipalities Contest", "France", "001").at("1301");
    assert_eq!(
        entry.scores(&[
            (("EA1ABC", "Spain", "20M", "SSB", "05019"), Ok(1)),
            (("EA1ABD", "Spain", "20M", "SSB", "05019"), Ok(1)),
            (("EA1ABD", "Spain", "40M", "SSB", "05019"), Ok(1)),
            (("EA4URE", "Spain", "40M", "SSB", "HQ"), Ok(1)),
            (("DL1ABC", "Germany", "40M", "SSB", "017"), Ok(1)),
        ]),
        (5, 3, 15)
    );
}

#[test]
fn spanish_phone_contests_count_a_station_once_a_day() {
    let entry = Entry::new("Concurso Nacional de Fonía", "Spain", "SE").signing("EA7ABC");
    let with = ("EA1ABC", "Spain", "20M", "SSB", "LU");
    let (sat, sun) = ("20270109", "20270110");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (sat, "1301", with, Ok(1)),
                (sun, "0501", with, Ok(1)),
                (sun, "0502", with, Err("dupe")),
                (
                    sun,
                    "0503",
                    ("EA8ABC", "Canary Islands", "20M", "SSB", "GC"),
                    Ok(1)
                ),
            ]
        ),
        (3, 4, 12)
    );
    // `EA7XYZ` is 7Z, and `EA7XYZ/1` is 1Z.
    let entry = Entry::new("Spanish National Suffixes Contest", "Spain", "SE").at("1701");
    assert_eq!(
        entry.scores(&[
            (("EA7XYZ", "Spain", "20M", "SSB", "SE"), Ok(1)),
            (("EB7ABZ", "Spain", "20M", "SSB", "MA"), Ok(1)),
            (("EA7XYZ/1", "Spain", "20M", "SSB", "LU"), Ok(1)),
            (("EA7XYZ", "Spain", "40M", "SSB", "SE"), Ok(1)),
        ]),
        (4, 3, 12)
    );
}

#[test]
fn years_licensed_are_points_in_rybnik() {
    let entry = Entry::new("SP Rybnicki Okręg Przemysłowy Contest", "Poland", "12");
    let day = "20261107";
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (
                    day,
                    "1401",
                    ("SP9ABC", "Poland", "80M", "SSB", "25R"),
                    Ok(25)
                ),
                (
                    day,
                    "1402",
                    ("SP9ABC", "Poland", "80M", "CW", "25R"),
                    Ok(25)
                ),
                (day, "1403", ("SP5ABC", "Poland", "80M", "CW", "25"), Ok(25)),
                (
                    day,
                    "1404",
                    ("SP5ABC", "Poland", "80M", "CW", "25"),
                    Err("dupe")
                ),
                (day, "1405", ("SP5ABD", "Poland", "40M", "CW", "01"), Ok(1)),
            ]
        )
        .2,
        76 + 2 * 5
    );
}

#[test]
fn romanian_championships_pass_a_code_on() {
    let entry = Entry::new("FRR CN US Contest, CW", "Romania", "001542");
    let with = |received| ("YO9ABC", "Romania", "80M", "CW", received);
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                ("20270301", "1600", with("001934"), Ok(2)),
                ("20270301", "1629", with("002357"), Err("dupe")),
                ("20270301", "1630", with("002357"), Ok(2)),
                ("20270308", "1759", with("044361"), Ok(2)),
                ("20270308", "1700", with("934"), Err("3 figures")),
            ]
        )
        .0,
        8
    );
    // The number is the first three figures of `001542`.
    let mut session = entry.session();
    session.log(entry.qso(with("001934")));
    assert_eq!(session.next_serial(), Some(2));
    assert_eq!(session.last_received().as_deref(), Some("001934"));
}

#[test]
fn south_america_and_silent_keys_in_cw() {
    let rules = "GACW World Wide South America CW Contest";
    let entry = Entry::new(rules, "US", "05");
    assert_eq!(
        entry.scores(&[
            (("PY2ABC", "Brazil", "20M", "CW", "11"), Ok(5)),
            (("DL1ABC", "Germany", "20M", "CW", "14"), Ok(3)),
            (("VE3ABC", "Canada", "20M", "CW", "04"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "05"), Ok(0)),
            (("K1ABC", "US", "20M", "CW", "05"), Err("dupe")),
            (("DL1ABC/MM", "sea", "20M", "CW", "31"), Ok(0)),
            (("K1ABC", "US", "160M", "CW", "05"), Err("not a band")),
        ]),
        // Five zones and four countries: a ship is in no country.
        (9, 9, 81)
    );
    let south = Entry::new(rules, "Brazil", "11");
    assert_eq!(
        south.scores(&[
            (("P40ABC", "Aruba", "20M", "CW", "09"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "05"), Ok(3)),
        ]),
        (4, 4, 16)
    );
    let keys = Entry::new("Silent Key Memorial Contest", "Hungary", "HA0XYZ");
    assert_eq!(
        keys.scores(&[
            (("HA5ABC", "Hungary", "80M", "CW", "N0CALL"), Ok(1)),
            (("DL1ABC", "Germany", "80M", "CW", "N0CALL"), Ok(1)),
            (("DL1ABC", "Germany", "40M", "CW", "N0CALL"), Ok(1)),
            (
                ("F5ABC", "France", "40M", "CW", "599"),
                Err("call of a silent key")
            ),
        ])
        .1,
        2
    );
}

#[test]
fn rtty_contests_of_poland_and_the_interest_group() {
    let entry = Entry::new("SP DX RTTY Contest", "Germany", "001");
    assert_eq!(
        entry.scores(&[
            (("SP5ABC", "Poland", "80M", "RTTY", "WA"), Ok(5)),
            (("SP5ABD", "Poland", "80M", "RTTY", "KA"), Ok(5)),
            (("SP5ABC", "Poland", "40M", "RTTY", "WA"), Ok(5)),
            (("DL2ABC", "Germany", "40M", "RTTY", "012"), Ok(2)),
            (("K1ABC", "US", "20M", "RTTY", "044"), Ok(10)),
            (("UA3ABC", "Russia", "20M", "RTTY", "044"), Err("Russia")),
        ]),
        // Three poviats and four countries by band, on two continents.
        (27, 7, 27 * 7 * 2)
    );
    let entry = Entry::new("IG-RY World Wide RTTY Contest", "Germany", "1990");
    assert_eq!(
        entry.scores(&[
            (("SP5ABC", "Poland", "80M", "RTTY", "1984"), Ok(1)),
            (("DL2ABC", "Germany", "80M", "RTTY", "1984"), Ok(1)),
            (("SP5ABC", "Poland", "40M", "RTTY", "1984"), Ok(1)),
            (("K1ABC", "US", "40M", "RTTY", "2001"), Ok(1)),
            (
                ("K1ABD", "US", "40M", "RTTY", "XX"),
                Err("year of the first licence")
            ),
        ]),
        // The one without a year is logged as typed.
        (5, 3, 15)
    );
}

#[test]
fn scry_begins_again_after_its_rest() {
    let contest = "RTTYops World Wide RTTY Contest (SCRY RTTY)";
    let entry = Entry::new(contest, "Germany", "1990");
    let norway = |band| ("LA1ABC", "Norway", band, "RTTY", "1984");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                ("20270827", "2200", norway("80M"), Ok(8)),
                ("20270828", "1159", norway("80M"), Err("dupe")),
                ("20270828", "1200", norway("40M"), Err("pauses")),
                ("20270829", "1159", norway("40M"), Err("pauses")),
                ("20270829", "1200", norway("80M"), Ok(8)),
                ("20270829", "2359", norway("20M"), Ok(5)),
                (
                    "20270829",
                    "2359",
                    ("SP2ABC", "Poland", "20M", "RTTY", "1984"),
                    Ok(5)
                ),
                (
                    "20270829",
                    "2359",
                    ("SP9ABC", "Poland", "20M", "RTTY", "1984"),
                    Ok(2)
                ),
                (
                    "20270829",
                    "2359",
                    ("K1ABC", "US", "80M", "RTTY", "2001"),
                    Ok(15)
                ),
                (
                    "20270829",
                    "2359",
                    ("DL2ABC", "Germany", "40M", "RTTY", "2001"),
                    Ok(6)
                ),
            ]
        ),
        // Years: 80 m three, 20 m one, 40 m one. Prefixes: LA1 on 80 m in
        // each period and on 20 m, and SP2.
        (49, 9, 441)
    );
    let north = Entry::new(contest, "Norway", "1990").at("0600");
    assert_eq!(north.scores(&[(norway("20M"), Ok(5))]).1, 1);
}

#[test]
fn clubs_and_keys_in_cw() {
    let entry = Entry::new("HSC High Speed CW Contest", "Germany", "NM");
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "80M", "CW", "1688"), Ok(5)),
            (("DL2ABC", "Germany", "80M", "CW", "NM"), Ok(2)),
            (("F5ABC", "France", "80M", "CW", "NM"), Ok(2)),
            (("F5ABC", "France", "40M", "CW", "NM"), Ok(2)),
        ]),
        (11, 3, 33)
    );
    let entry = Entry::new("UFT Meet (Rencontres UFT)", "France", "300").at("0600");
    assert_eq!(
        entry.scores(&[
            (("F8UFT", "France", "80M", "CW", "001"), Ok(20)),
            (("F8UFT", "France", "40M", "CW", "001"), Ok(20)),
            (("F5ABC", "France", "40M", "CW", "12"), Ok(5)),
            (("K1ABC", "US", "20M", "CW", "15"), Ok(10)),
            (("DL1ABC", "Germany", "40M", "CW", "NM"), Ok(1)),
            (("K1ABD", "US", "20M", "CW", "NM"), Ok(2)),
        ]),
        (58, 4, 232)
    );
    let entry = Entry::new("Latvian Mechanical Key Activity", "Latvia", "62 S");
    assert_eq!(
        entry
            .scores(&[
                (("YL2ABC", "Latvia", "80M", "CW", "64 S"), Ok(64)),
                (("YL3ABC", "Latvia", "80M", "CW", "60 B"), Ok(60)),
                (("YL3ABC", "Latvia", "80M", "CW", "60 B"), Err("dupe")),
                (("YL4ABC", "Latvia", "80M", "CW", "60 X"), Err("bug")),
            ])
            // The one with a wrong key is logged as typed.
            .0,
        184
    );
}

#[test]
fn tesla_pays_by_steps_of_distance() {
    let entry = Entry::new("Tesla Memorial HF CW Contest", "Germany", "001 JO31");
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "80M", "CW", "014 JO62"), Ok(10)),
            (("DL1ABC", "Germany", "40M", "CW", "015 JO62"), Ok(10)),
            (("YO3ABC", "Romania", "40M", "CW", "015 KN34"), Ok(16)),
            (("K1ABC", "US", "40M", "CW", "015 FN31"), Ok(32)),
            (("VK3ABC", "Australia", "40M", "CW", "015 QF22"), Ok(45)),
        ]),
        (113, 0, 113)
    );
}

#[test]
fn weekly_rtty_practice() {
    let entry = Entry::new("Weekly RTTY Test (WRT)", "US", "PAT CT");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "80M", "RTTY", "SAM MA"), Ok(1)),
            (("K1ABC", "US", "40M", "RTTY", "SAM MA"), Ok(1)),
            (("K1ABC", "US", "40M", "RTTY", "SAM MA"), Err("dupe")),
            (("DL1ABC", "Germany", "20M", "RTTY", "UWE DL"), Ok(1)),
        ]),
        (3, 2, 6)
    );
    let entry = Entry::new("NCCC Sprint (NS), RTTY", "US", "1 PAT CT");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "80M", "RTTY", "1 SAM MA"), Ok(1)),
            (("K1ABC", "US", "80M", "RTTY", "1 SAM MA"), Err("dupe")),
            (("K2ABC", "US", "80M", "RTTY", "4 KIM NY"), Ok(1)),
            (("K1ABC", "US", "80M", "RTTY", "2 SAM MA"), Ok(1)),
            (("P40ABC", "Aruba", "80M", "RTTY", "9 LEE P4"), Ok(1)),
        ]),
        (4, 3, 12)
    );
}

#[test]
fn german_districts_count_their_own_doks() {
    let entry = Entry::new("DARC RTTY Short Contest", "Germany", "L04");
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "80M", "RTTY", "B12"), Ok(1)),
            (("DL2ABC", "Germany", "80M", "RTTY", "NM"), Ok(1)),
            (("F5ABC", "France", "40M", "RTTY", "017"), Ok(1)),
        ]),
        (3, 4, 12)
    );
    let name = "HSW Contest of Lower Saxony, Saxony and Saxony-Anhalt, 80 and 10 m CW";
    let entry = Entry::new(name, "Germany", "001 W22");
    let at = |time, contact, points| ("20270828", time, contact, points);
    let dl = |call, band, dok| (call, "Germany", band, "CW", dok);
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                at("0700", dl("DL1ABC", "80M", "004 H08"), Ok(1)),
                at("0759", dl("DL2ABC", "80M", "004 L04"), Ok(1)),
                at("0759", dl("DL2ABC", "10M", "004 L04"), Err("own hour")),
                at("0830", dl("DL3ABC", "10M", "004 SAX"), Err("own hour")),
                at("0900", dl("DL3ABC", "10M", "004 SAX"), Ok(1)),
                at("0901", ("F5ABC", "France", "10M", "CW", "004"), Ok(1)),
            ]
        ),
        (4, 2, 8)
    );
    let entry = Entry::new("Thüringen Contest, 2 m CW and SSB", "Germany", "X01");
    assert_eq!(
        entry.scores(&[(("DL1ABC", "Germany", "2M", "SSB", "B12"), Ok(1))]),
        (1, 1, 1)
    );
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "2M", "SSB", "X12"), Ok(1)),
            (("DL2ABC", "Germany", "2M", "SSB", "Z83"), Ok(1)),
            (("DL2ABC", "Germany", "2M", "CW", "Z83"), Err("dupe")),
        ]),
        (2, 2, 4)
    );
    let entry = Entry::new("Thüringen Contest, 2 m FT4", "Germany", "X01");
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "2M", "FT4", "X12"), Ok(1)),
            (("DL2ABC", "Germany", "2M", "FT4", "X00"), Ok(1)),
        ]),
        (2, 1, 2)
    );
}

#[test]
fn hesse_counts_its_doks_and_every_special_one() {
    let entry = Entry::new("Hessen Contest, 80 and 40 m", "Germany", "F34");
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "80M", "CW", "F12"), Ok(1)),
            (("DL1ABC", "Germany", "80M", "SSB", "F12"), Ok(1)),
            (("DL2ABC", "Germany", "80M", "SSB", "B12"), Ok(1)),
            (("DL3ABC", "Germany", "80M", "SSB", "DVF"), Ok(1)),
            (("DL4ABC", "Germany", "40M", "SSB", "Z25"), Ok(1)),
            (("DL5ABC", "Germany", "40M", "SSB", "NM"), Ok(1)),
            (("F5ABC", "France", "40M", "SSB", "NM"), Ok(1)),
        ]),
        (7, 3, 21)
    );
    let entry = Entry::new("Hessen Contest, 144 MHz", "Germany", "F34 JO40OW");
    let score = entry.scores(&[(("DL1ABC", "Germany", "2M", "SSB", "DVF JO40AA"), Ok(131))]);
    assert_eq!(score.1, 1, "the locator is no DOK");
}

#[test]
fn berlin_and_the_north_east_count_from_inside_and_outside() {
    let name = "Brandenburg-Berlin Contest, 80 and 40 m";
    let contacts = [
        (("DL1ABC", "Germany", "80M", "CW", "D12"), Ok(3)),
        (("DL2ABC", "Germany", "80M", "CW", "L04"), Ok(1)),
        (("DL3ABC", "Germany", "80M", "CW", "NM"), Ok(1)),
        (("F5ABC", "France", "80M", "CW", "007"), Ok(1)),
        (("F5ABC", "France", "80M", "SSB", "007"), Err("own band")),
    ];
    let inside = Entry::new(name, "Germany", "Y11").at("0730");
    assert_eq!(inside.scores(&contacts), (6, 2, 12));
    let outside = Entry::new(name, "Germany", "L04").at("0730");
    assert_eq!(outside.scores(&contacts), (6, 1, 6));

    let name = "Mecklenburg-Vorpommern Contest, 80 and 160 m";
    let contacts = [
        (("DL1ABC", "Germany", "80M", "CW", "001 V12"), Ok(3)),
        (("DL1ABC", "Germany", "80M", "SSB", "002 V12"), Ok(3)),
        (("DL2ABC", "Germany", "80M", "CW", "001 L04"), Ok(1)),
        (("DL3ABC", "Germany", "80M", "CW", "001 NM"), Ok(1)),
        (("F5ABC", "France", "80M", "CW", "007"), Ok(1)),
    ];
    let inside = Entry::new(name, "Germany", "001 V22").at("1400");
    assert_eq!(inside.scores(&contacts), (9, 3, 27));
    let outside = Entry::new(name, "France", "001").at("1400");
    assert_eq!(outside.scores(&contacts), (9, 1, 9));
    let name = "Mecklenburg-Vorpommern Contest, 70 cm and 2 m";
    let entry = Entry::new(name, "Germany", "V22 JO54WC").at("1800");
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "2M", "FM", "V06 JO54WC"), Ok(3)),
            (("DL1ABC", "Germany", "2M", "SSB", "V06 JO54WC"), Ok(3)),
            (("DL3ABC", "Germany", "2M", "SSB", "NM JO63SB"), Ok(1)),
            (
                ("DL3ABC", "Germany", "70CM", "SSB", "NM JO63SB"),
                Err("own hour")
            ),
        ]),
        (7, 1, 7)
    );
    let entry = Entry::new("Ruhrgebiet VHF/UHF Activity", "Germany", "L04");
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "2M", "FM", "L11"), Ok(1)),
            (("DL1ABC", "Germany", "2M", "SSB", "L11"), Ok(2)),
            (("DL1ABC", "Germany", "70CM", "CW", "L11"), Ok(4)),
            (("DL2ABC", "Germany", "70CM", "CW", "DRG"), Ok(4)),
            (("DL3ABC", "Germany", "70CM", "CW", "B12"), Ok(4)),
        ]),
        (15, 2, 30)
    );
}

#[test]
fn police_radio_club_adds_the_bands_up() {
    let entry = Entry::new("IPA Radio Club Contest, CW", "Germany", "001 IPA");
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "80M", "CW", "014 IPA"), Ok(5)),
            (("F5ABC", "France", "80M", "CW", "014 IPA"), Ok(5)),
            (("F5ABD", "France", "80M", "CW", "014"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "014 IPA CT"), Ok(5)),
            (("DL2ABC", "Germany", "40M", "CW", "014"), Ok(1)),
        ]),
        // 80 m has 11 points and two countries, 20 m 5 points with a country
        // and a state, and 40 m no multiplier.
        (17, 4, 11 * 2 + 5 * 2)
    );
}

#[test]
fn state_parties_with_bonuses_and_dx() {
    // A county of Colorado is Colorado too, and all DX is one.
    let colorado = Entry::new("Colorado QSO Party", "US", "DEN");
    assert_eq!(
        colorado.scores(&[
            (("K0ABC", "US", "20M", "CW", "ELP"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "CT"), Ok(2)),
            (("K3ABC", "US", "20M", "SSB", "DC"), Ok(2)),
            (("DL5ABC", "Germany", "20M", "CW", "DX"), Ok(2)),
            (("F5ABC", "France", "20M", "CW", "DX"), Ok(2)),
            (("K1ABD", "US", "20M", "RTTY", "MA"), Err("RTTY")),
            (("K1ABC", "US", "160M", "CW", "CT"), Err("160m")),
        ]),
        (10, 5, 50)
    );
    let virginia = Entry::new("West Virginia QSO Party", "US", "CT");
    assert_eq!(
        virginia.scores(&[
            (("W8WVA", "US", "20M", "CW", "KAN"), Ok(2)),
            (("W8WVA", "US", "20M", "RTTY", "KAN"), Ok(2)),
            (("W8WVA", "US", "20M", "FT8", "KAN"), Err("dupe")),
            (("W8ABC", "US", "20M", "SSB", "WOO"), Ok(1)),
        ]),
        (5, 2, 10 + 200)
    );
    // In Illinois CW and digital are one mode, and no FT8 counts.
    let illinois = Entry::new("Illinois QSO Party", "US", "COOK");
    let dx = |call, at| ((call, at, "20M", "CW", "DX"), Ok(2));
    assert_eq!(
        illinois.scores(&[
            dx("DL5ABC", "Germany"),
            dx("F5ABC", "France"),
            (("W9AWE", "US", "20M", "CW", "ADAM"), Ok(2)),
            (("W9AWE", "US", "20M", "RTTY", "ADAM"), Err("dupe")),
            (("W9OAB", "US", "20M", "SSB", "ADAM"), Ok(1)),
            (("K9ABC", "US", "20M", "FT8", "WILL"), Err("FT8")),
        ]),
        (7, 3, 21 + 200)
    );
    // Counties count on each band from outside New Hampshire, once inside.
    let twice = [
        (("K1ABC", "US", "20M", "CW", "BEL"), Ok(2)),
        (("K1ABC", "US", "40M", "CW", "BEL"), Ok(2)),
    ];
    let away = Entry::new("New Hampshire QSO Party", "US", "CT");
    assert_eq!(away.scores(&twice), (4, 2, 8));
    let home = Entry::new("New Hampshire QSO Party", "US", "COO");
    assert_eq!(home.scores(&twice), (4, 1, 4));
    // New Jersey writes NF for Newfoundland and Labrador.
    let mut jersey = Entry::new("New Jersey QSO Party", "US", "BURL");
    jersey.power = Some("QRP");
    assert_eq!(
        jersey.scores(&[
            (("VO1ABC", "Canada", "20M", "SSB", "NF"), Ok(1)),
            (("VO1ABD", "Canada", "20M", "SSB", "NL"), Ok(1)),
            (("K2ABC", "US", "20M", "RTTY", "OCEA"), Ok(2)),
            (("F5ABC", "France", "20M", "CW", "DX"), Ok(2)),
        ]),
        (6, 3, 18 * 4)
    );
}

#[test]
fn delaware_pays_more_to_those_outside_and_idaho_to_low_power() {
    let away = Entry::new("Delaware QSO Party", "US", "CT");
    assert_eq!(
        away.scores(&[
            (("K3ABC", "US", "20M", "SSB", "NDE"), Ok(10)),
            (("K3ABC", "US", "20M", "RTTY", "NDE"), Ok(20)),
            (("K3ABC", "US", "40M", "CW", "NDE"), Ok(20)),
            (("K3ABC", "US", "2M", "FM", "NDE"), Ok(1)),
        ]),
        (51, 3, 153)
    );
    // A county is points and no multiplier for a station of Delaware.
    let home = Entry::new("Delaware QSO Party", "US", "KDE");
    assert_eq!(
        home.scores(&[
            (("K3ABC", "US", "20M", "SSB", "NDE"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "CT"), Ok(2)),
            (("F5ABC", "France", "20M", "CW", "DX"), Ok(2)),
        ]),
        (5, 2, 10)
    );
    let mut idaho = Entry::new("Idaho QSO Party", "US", "CT");
    idaho.power = Some("5 watts or less");
    assert_eq!(
        idaho.scores(&[
            (("K7ABC", "US", "20M", "SSB", "ADA"), Ok(5)),
            (("K7ABC", "US", "20M", "CW", "ADA"), Ok(5)),
            (("K7ABC", "US", "20M", "FT8", "ADA"), Err("FT8")),
        ]),
        (10, 2, 20)
    );
    idaho.power = None;
    let usual = [(("K7ABC", "US", "20M", "SSB", "ADA"), Ok(1))];
    assert_eq!(idaho.scores(&usual), (1, 1, 1));
}

#[test]
fn grid_squares_count_in_groups_in_vermont_and_mississippi() {
    let squares = ["FN31", "FN41", "EN53", "EM12", "DM43", "EL98", "FM18"];
    let calls = [
        "K1ABC", "K1ABD", "K1ABE", "K1ABF", "K1ABG", "K1ABH", "K1ABJ",
    ];
    let ft8 = |n: usize| -> Vec<(Contact, Result<u32, &'static str>)> {
        let heard = calls.iter().zip(squares).take(n);
        heard
            .map(|(call, square)| ((*call, "US", "20M", "FT8", square), Ok(2)))
            .collect()
    };
    // Three squares make one multiplier in Vermont, rounded down, and the
    // entrant sends a square.
    let vermont = Entry::new("Vermont QSO Party", "US", "FN34");
    for (n, multipliers) in [(1, 0), (2, 0), (3, 1), (5, 1), (6, 2), (7, 2)] {
        assert_eq!(vermont.scores(&ft8(n)).1, multipliers, "{n}");
    }
    // Four in Mississippi, rounded up.
    let mississippi = Entry::new("Mississippi QSO Party", "US", "EM42");
    for (n, multipliers) in [(1, 1), (4, 1), (5, 2), (7, 2)] {
        assert_eq!(mississippi.scores(&ft8(n)).1, multipliers, "{n}");
        let mut session = mississippi.session();
        for (contact, _) in ft8(n) {
            session.log(mississippi.qso(contact));
        }
        let board = session.board();
        let on_board: usize = board.iter().flat_map(|r| r.multipliers.values()).sum();
        let by_band: usize = session.by_band().iter().map(|b| b.multipliers).sum();
        assert_eq!((on_board, by_band), (multipliers, multipliers), "{n}");
    }
    // From outside, each square of the state counts, on the bands of FT8.
    let mut away = Entry::new("Vermont QSO Party", "US", "CT");
    away.power = Some("More than 5 and up to 150 watts");
    assert_eq!(
        away.scores(&[
            (("K1ABC", "US", "20M", "FT8", "FN34"), Ok(2)),
            (("K1ABD", "US", "30M", "FT4", "FN33"), Ok(2)),
            (("K1ABE", "US", "20M", "FT8", "FN31"), Err("Vermont")),
            (("K1ABC", "US", "30M", "CW", "CHI"), Err("Vermont")),
            (("K1ABC", "US", "20M", "RTTY", "CHI"), Ok(2)),
            (("K1ABC", "US", "2M", "FM", "CHI"), Ok(1)),
            (("K1ABC", "US", "2M", "SSB", "CHI"), Err("dupe")),
            (("W1NVT", "US", "20M", "CW", "CHI"), Ok(3)),
        ]),
        // Two squares, the county in RTTY, phone and CW, and the club.
        (10, 6, 90)
    );
}

#[test]
fn hawaii_and_south_dakota_take_squares_from_digital_stations() {
    let away = Entry::new("Hawaii QSO Party", "US", "CT");
    assert_eq!(
        away.scores(&[
            (("KH6ABC", "Hawaii", "20M", "SSB", "HON"), Ok(2)),
            (("KH6ABC", "Hawaii", "40M", "SSB", "HON"), Ok(2)),
            (("KH6ABD", "Hawaii", "20M", "FT8", "BL11"), Ok(3)),
            (("K1ABC", "US", "20M", "FT8", "FN31"), Err("Hawaii")),
        ]),
        (7, 2, 14)
    );
    let dakota = Entry::new("South Dakota QSO Party", "US", "YANK");
    assert_eq!(
        dakota.scores(&[
            (("W0OJY", "US", "20M", "CW", "YANK"), Ok(2)),
            (("W0OJY", "US", "40M", "CW", "YANK"), Ok(2)),
            (("K1ABC", "US", "20M", "FT8", "FN31"), Ok(1)),
            (("K1ABD", "US", "20M", "FT8", "FN31"), Ok(1)),
            (("K1ABC", "US", "20M", "SSB", "CT"), Ok(1)),
        ]),
        (7, 3, 21 + 100)
    );
}

#[test]
fn club_parties_and_the_skeeter_hunt() {
    let mut yl = Entry::new("YL/OM Contest, CW and digital", "US", "1 CT");
    yl.power = Some("More than 5 and up to 100 watts");
    assert_eq!(
        yl.scores(&[
            (("K1ABC", "US", "20M", "CW", "4 EMA"), Ok(1)),
            (("K1ABC", "US", "20M", "RTTY", "5 EMA"), Err("dupe")),
            (("K1ABC", "US", "40M", "RTTY", "6 EMA"), Ok(1)),
            (("VE3XYZ", "Canada", "20M", "CW", "7 ON"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "8 F"), Ok(1)),
            (("F5ABD", "France", "20M", "SSB", "8 F"), Err("SSB")),
        ]),
        (4, 3, 18)
    );
    let club = Entry::new("Club QSO Party", "US", "C");
    assert_eq!(
        club.scores(&[
            (("K1ABC", "US", "20M", "SSB", "R"), Ok(100)),
            (("K1ABH", "US", "20M", "SSB", "RD"), Ok(100)),
            (("K1ABD", "US", "20M", "SSB", "U"), Ok(50)),
            (("K1ABE", "US", "2M", "FM", "C"), Ok(5)),
            (("K1ABF", "US", "20M", "CW", "N"), Ok(3)),
            (("K1ABG", "US", "20M", "FT8", "Y"), Ok(20)),
        ]),
        (278, 0, 278)
    );
    let mut skeeter = Entry::new("NJQRP Skeeter Hunt", "US", "CT 7");
    skeeter.power = Some("Portable, home brewed or kit");
    assert_eq!(
        skeeter.scores(&[
            (("K2ABC", "US", "20M", "CW", "NJ 13"), Ok(3)),
            (("K2ABC", "US", "40M", "CW", "NJ 13"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "MA 5W"), Ok(2)),
            (("K1ABD", "US", "20M", "SSB", "MA 10W"), Ok(2)),
            (("K1ABE", "US", "20M", "CW", "MA 10W"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "F 100W"), Ok(1)),
        ]),
        (12, 3, 36 * 4)
    );
}

#[test]
fn a_club_station_of_the_epc_is_five_multipliers() {
    let entry = Entry::new("EPC QSO Party", "US", "123");
    assert_eq!(
        entry.scores(&[
            (("DL5ABC", "Germany", "80M", "BPSK63", "4567"), Ok(6)),
            (("DL5ABC", "Germany", "20M", "BPSK63", "4567"), Ok(4)),
            (("DL0EPC/P", "Germany", "20M", "BPSK63", "89"), Ok(4)),
            (("VE3XYZ", "Canada", "15M", "BPSK63", "90"), Ok(3)),
            (("K1ABC", "US", "10M", "BPSK63", "91"), Ok(1)),
            (("K1ABD", "US", "10M", "RTTY", "92"), Err("RTTY")),
        ]),
        (18, 9, 162)
    );
}

/// A contact on a day of January 2027, of which the 2nd is a Saturday.
fn on_day(entry: &Entry, contact: Contact, day: u8, time: &str) -> Qso {
    let mut qso = entry.qso(contact);
    qso.qso_date = UtcDate::parse_adif(&format!("202701{day:02}")).unwrap();
    qso.time_on = UtcTime::parse_adif(time).unwrap();
    qso
}

#[test]
fn john_moyle_counts_hf_and_vhf_apart_in_blocks_of_three_hours() {
    let entry = Entry::new("John Moyle Memorial Field Day", "Australia", "1");
    let mut session = entry.session();
    let mut log = |contact: Contact, time: &str| {
        let seen = session.log(on_day(&entry, contact, 2, time));
        (seen.points, seen.dupe)
    };
    let cw = ("VK4ABC", "Australia", "40M", "CW", "1");
    assert_eq!(log(cw, "0100"), (2, false));
    assert!(log(cw, "0359").1);
    // A new block starts at 0400, and the prefix counts again in it.
    assert_eq!(log(cw, "0400"), (2, false));
    let ssb = ("VK4ABC", "Australia", "40M", "SSB", "2");
    assert_eq!(log(ssb, "0401"), (1, false));
    let fm = ("VK4ABC", "Australia", "40M", "FM", "2");
    assert!(log(fm, "0402").1);
    let abroad = ("K1ABC", "US", "20M", "CW", "3");
    assert_eq!(log(abroad, "0403"), (2, false));
    let high = ("VK3ABC", "Australia", "2M", "FM", "4");
    assert_eq!(log(high, "0404"), (1, false));
    // HF: 7 points and 3 prefixes. VHF: 1 and 1.
    let score = session.score();
    assert_eq!((score.points, score.multipliers), (8, 4));
    assert_eq!(score.total, 7 * 3 + 1);
    let away = Entry::new("John Moyle Memorial Field Day", "US", "1");
    let two = [
        (("K1ABC", "US", "20M", "CW", "3"), Err("Australia")),
        (("VK3ABC", "Australia", "20M", "CW", "3"), Ok(2)),
    ];
    assert_eq!(away.scores(&two), (2, 1, 2));
}

#[test]
fn remembrance_day_pays_more_at_night_on_top_band_and_in_cw() {
    let day = Entry::new("Remembrance Day Contest, eastern time", "Australia", "25");
    let contacts = |times: u32| {
        [
            (("VK4ABC", "Australia", "40M", "SSB", "30"), Ok(times)),
            (("VK4ABC", "Australia", "40M", "FM", "30"), Err("dupe")),
            (("VK4ABC", "Australia", "40M", "CW", "30"), Ok(2 * times)),
            (("VK4ABC", "Australia", "40M", "RTTY", "30"), Err("dupe")),
            (("ZL1ABC", "New Zealand", "160M", "CW", "5"), Ok(4 * times)),
            (("ZL1ABC", "New Zealand", "23CM", "FM", "5"), Ok(2 * times)),
            (("VK4ABC", "Australia", "70CM", "FT8", "5"), Err("FT8")),
            (("K1ABC", "US", "20M", "SSB", "5"), Err("only VK")),
        ]
    };
    assert_eq!(day.at("0300").scores(&contacts(1)).2, 9);
    let night = Entry::new("Remembrance Day Contest, eastern time", "Australia", "25");
    assert_eq!(night.at("1500").scores(&contacts(3)).2, 27);
    let west = Entry::new("Remembrance Day Contest, western time", "Australia", "25");
    assert_eq!(west.at("1500").scores(&contacts(1)).2, 9);
}

#[test]
fn shires_count_on_each_band_in_each_mode() {
    let home = Entry::new("VK Shires Contest", "Australia", "BR4");
    assert_eq!(
        home.scores(&[
            (("VK4ABC", "Australia", "40M", "SSB", "BN4"), Ok(1)),
            (("VK4ABC", "Australia", "40M", "CW", "BN4"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "05"), Ok(1)),
            (("K1ABD", "US", "20M", "CW", "5"), Ok(1)),
            // A rover in another shire is a new station.
            (("VK4ABC", "Australia", "40M", "SSB", "RS4"), Ok(1)),
            (("VK4ABC", "Australia", "40M", "SSB", "RS4"), Err("dupe")),
        ]),
        (5, 4, 20)
    );
    let away = Entry::new("VK Shires Contest", "US", "5");
    assert_eq!(
        away.scores(&[
            (("VK4ABC", "Australia", "20M", "SSB", "BN4"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "5"), Err("Australia")),
        ]),
        (1, 1, 1)
    );
}

#[test]
fn contests_of_the_ladies() {
    let om = Entry::new("ALARA Contest", "Australia", "1 OM Otto");
    assert_eq!(
        om.scores(&[
            (("VK4ABC", "Australia", "40M", "SSB", "2 ALARA Ada"), Ok(5)),
            (
                ("VK4ABC", "Australia", "40M", "SSB", "3 ALARA Ada"),
                Err("dupe")
            ),
            (("VK4ABD", "Australia", "40M", "CW", "2 YL Eva"), Ok(8)),
            (("VK4ABE", "Australia", "40M", "CW", "2 OM Max"), Err("YL")),
        ]),
        (13, 0, 13)
    );
    let party = "AGCW YL-CW Party";
    let yl = Entry::new(party, "Germany", "1 YL Rosel");
    assert_eq!(
        yl.scores(&[
            (("DL1ABC", "Germany", "80M", "CW", "4 YL Eva"), Ok(2)),
            (("DL1ABD", "Germany", "80M", "CW", "5 OM Otto"), Ok(1)),
            (("F5ABC", "France", "80M", "CW", "5 OM Luc"), Ok(1)),
        ]),
        (4, 0, 4 + 2)
    );
    let om = Entry::new(party, "Germany", "1 OM Otto");
    let two = [
        (("DL1ABD", "Germany", "80M", "CW", "5 OM Max"), Ok(0)),
        (("DL1ABC", "Germany", "80M", "CW", "4 YL Eva"), Ok(1)),
    ];
    assert_eq!(om.scores(&two).0, 1);
}

#[test]
fn western_electric_scores_each_mode_by_itself_in_its_own_periods() {
    let entry = Entry::new("CQ Western Electric Contest", "US", "Ada ZZ 3");
    let mut session = entry.session();
    let mut log = |contact: Contact, day: u8, time: &str| {
        let seen = session.log(on_day(&entry, contact, day, time));
        seen.not_counted.is_none().then_some(seen.points)
    };
    let cw = ("K1ABC", "US", "20M", "CW", "Max MT 30");
    let ssb = ("K1ABC", "US", "20M", "SSB", "Max MT 30");
    assert_eq!(log(cw, 2, "1900"), Some(30));
    assert_eq!(log(ssb, 2, "1910"), None);
    assert_eq!(log(ssb, 3, "1910"), Some(30));
    let other = ("K1ABD", "US", "20M", "CW", "Eva IH 12");
    assert_eq!(log(other, 3, "0110"), None);
    assert_eq!(log(other, 4, "0110"), Some(12));
    let neither = ("K1ABE", "US", "20M", "CW", "Eva ZZ 12");
    assert_eq!(log(neither, 4, "0111"), None);
    // CW: 42 points from 2 places. Phone: 30 from 1.
    let score = session.score();
    assert_eq!((score.points, score.multipliers), (72, 3));
    assert_eq!(score.total, 84 + 30);
}

#[test]
fn a_lodge_counts_itself() {
    let lodge = Entry::new("Masonic Lodges on the Air", "US", "248");
    assert_eq!(
        lodge.scores(&[
            (("K1ABC", "US", "20M", "SSB", "OH"), Ok(1)),
            (("K1ABD", "US", "20M", "SSB", "564"), Ok(1)),
            (("K1ABD", "US", "40M", "SSB", "564"), Ok(1)),
            (("VE3XYZ", "Canada", "40M", "SSB", "DX"), Ok(1)),
        ]),
        (4, 2, 8)
    );
    let home = Entry::new("Masonic Lodges on the Air", "US", "CT");
    assert_eq!(
        home.scores(&[
            (("K1ABC", "US", "20M", "SSB", "OH"), Err("lodge")),
            (("K1ABD", "US", "20M", "SSB", "564"), Ok(1)),
        ]),
        (1, 1, 1)
    );
}

#[test]
fn clocks_and_mirrors_in_the_time_zone_challenge() {
    // The four examples of the rules.
    for (mine, theirs, points) in [
        ("0000Z", "0300E", 4),
        ("0530E", "0800E", 3),
        ("1100E", "1100W", 3),
        ("1245E", "0345W", 8),
        ("0900E", "0900W", 7),
        ("0600W", "0600W", 1),
    ] {
        let mut entry = Entry::new("World Time Zone Challenge", "US", mine);
        // One of the examples is an offset that nobody uses.
        entry
            .contest
            .lists
            .get_mut("offsets")
            .unwrap()
            .push("0345W".into());
        let one = [(("K1ABC", "US", "20M", "CW", theirs), Ok(points))];
        assert_eq!(entry.scores(&one).0, u64::from(points), "{mine} {theirs}");
    }
    let entry = Entry::new("World Time Zone Challenge", "US", "0400W");
    let contacts = [
        (("ZS1ABC", "South Africa", "20M", "CW", "0200E"), Ok(7)),
        (("PY0F", "Fernando de Noronha", "20M", "CW", "0200W"), Ok(3)),
        (("ZS1ABC", "South Africa", "40M", "CW", "0200E"), Ok(7)),
        (("ZS1ABC", "South Africa", "40M", "SSB", "0200E"), Ok(7)),
        (("G3ABC", "England", "40M", "SSB", "0000Z"), Ok(5)),
    ];
    // Four offsets on their bands, and one pair in the whole log.
    assert_eq!(entry.scores(&contacts), (29, 5, 145));
    let mut session = entry.session();
    for (contact, _) in contacts {
        session.log(entry.qso(contact));
    }
    let on_bands: usize = session.by_band().iter().map(|b| b.multipliers).sum();
    assert_eq!(on_bands, 5);
}

#[test]
fn the_six_metre_group_adds_points_for_what_is_new() {
    let entry = Entry::new("UKSMG Summer Es Contest", "England", "1 IO90IR");
    let (points, _, total) =
        entry.scores(&[(("G5KW", "England", "6M", "SSB", "67 IO90IR 2952"), Ok(0))]);
    // A country, a square, a member and one of the committee.
    assert_eq!(total, points as i64 + 1500 + 1000);
    let far = entry.scores(&[(("EA5NW", "Spain", "6M", "CW", "7 IM98AA"), Ok(1414))]);
    assert_eq!(far.2, far.0 as i64 + 1000 + 1000);
}

#[test]
fn contests_of_the_russian_union_count_regions_by_the_call() {
    for name in [
        "Russia Youth Contest (SRR Junior)",
        "A. S. Popov Cup for Youth",
        "Druzhba Youth Contest",
    ] {
        let entry = Entry::new(name, "Russia", "15001").at("0705");
        assert_eq!(
            entry.scores(&[
                (("RA3LBC", "Russia", "40M", "SSB", "14001"), Ok(1)),
                // The same region under another figure, and a new band.
                (("R2LAB", "Russia", "40M", "SSB", "16002"), Ok(1)),
                (("RA3LBC", "Russia", "20M", "SSB", "14003"), Ok(1)),
                (("UA9ABC", "Asiatic Russia", "40M", "SSB", "17004"), Ok(1)),
                (("UN7ABC", "Kazakhstan", "40M", "SSB", "18005"), Ok(1)),
                // Another area after the call, or an anniversary number, does
                // not say the region.
                (("RA3LBC/9", "Asiatic Russia", "40M", "SSB", "14006"), Ok(1)),
                (("R90AB", "Russia", "40M", "SSB", "14007"), Ok(1)),
            ]),
            (7, 3, 21)
        );
        let session = entry.session();
        assert!(session
            .check(&entry.qso(("K1ABC", "US", "40M", "CW", "14001")))
            .not_counted
            .is_some());
    }

    let entry = Entry::new("First Space Flight Cup", "France", "1").at("0405");
    assert_eq!(
        entry.scores(&[
            (("RA3LBC", "Russia", "40M", "CW", "1"), Ok(1)),
            (("RA3LBC", "Russia", "40M", "SSB", "2"), Ok(1)),
            (("R3LAB", "Russia", "80M", "CW", "3"), Ok(1)),
            (("R3AAB", "Russia", "80M", "CW", "4"), Ok(1)),
            (("F5ABC", "France", "80M", "CW", "5"), Ok(1)),
        ]),
        // Russia and a region on 40 m; Russia, two regions and France on 80 m.
        (5, 6, 30)
    );
}

#[test]
fn rounds_let_a_station_count_again() {
    let mut entry = Entry::new("Druzhba Youth Contest", "Russia", "15001");
    let mut session = entry.session();
    let same = ("RA3LBC", "Russia", "40M", "SSB", "14001");
    for (time, dupe) in [("0705", false), ("0729", true), ("0733", false)] {
        entry.time = time;
        let qso = entry.qso(same);
        assert_eq!(session.check(&qso).dupe, dupe, "{time}");
        session.add(qso);
    }
}

#[test]
fn russian_championship_counts_zones_by_the_number_sent() {
    let entry = Entry::new("Russian Championship, CW", "Russia", "2#").at("1705");
    assert_eq!(
        entry.scores(&[
            (("UA0ZBC", "Asiatic Russia", "40M", "CW", "7001"), Ok(23)),
            (("RA3LBC", "Russia", "40M", "CW", "21001"), Ok(11)),
            (("RA3LBC", "Russia", "80M", "CW", "21002"), Ok(11)),
            (("RA1ABC", "Russia", "80M", "CW", "1003"), Ok(12)),
        ]),
        // Four zones by band and three regions, at 50 points each.
        (57, 0, 57 + 350)
    );
    let session = entry.session();
    let wrong = session.check(&entry.qso(("RA3LBC", "Russia", "40M", "CW", "9001")));
    assert!(wrong.exchange.is_some());

    // The zone in front of the number is not part of it.
    let entry = Entry::new("Russian Championship, SSB", "Russia", "2#").at("1705");
    let mut rules = entry.session().rules().clone();
    rules.sent = Some("2#".into());
    rules.serial_at = Some(0);
    let mut session = ContestSession::new(rules);
    let mut qso = entry.qso(("RA3LBC", "Russia", "40M", "SSB", "2001"));
    qso.stx = Some("2017".into());
    session.add(qso);
    assert_eq!(session.next_serial(), Some(18));
}

#[test]
fn asiatic_championship_counts_tens_of_degrees() {
    let entry = Entry::new(
        "Championship of the Asiatic Part of Russia",
        "Asiatic Russia",
        "69#",
    )
    .at("1305");
    assert_eq!(
        entry.scores(&[
            // The sponsor's example: 6 less 4 and 13 less 9.
            (
                ("RX0LBC", "Asiatic Russia", "80M", "CW", "413001"),
                Ok(5 + 6)
            ),
            (
                ("RX0LBC", "Asiatic Russia", "80M", "SSB", "413002"),
                Ok(5 + 6)
            ),
            (("RW9HBC", "Asiatic Russia", "40M", "CW", "69003"), Ok(5)),
        ]),
        (27, 0, 27)
    );
    let session = entry.session();
    let short = session.check(&entry.qso(("RX0LBC", "Asiatic Russia", "80M", "CW", "41")));
    assert!(short.not_counted.unwrap().contains("69001"));
}

#[test]
fn cq_m_counts_the_countries_of_the_russian_award() {
    let entry = Entry::new("CQ-M International DX Contest", "France", "1").at("1205");
    assert_eq!(
        entry.scores(&[
            (("RA3LBC", "Russia", "20M", "CW", "1"), Ok(2)),
            // Tatarstan is a country of its own, and Siberia is Russia.
            (("RA4PBC", "Russia", "20M", "CW", "2"), Ok(2)),
            (("UA9OBC", "Asiatic Russia", "20M", "CW", "3"), Ok(2)),
            (("JA1ABC", "Japan", "20M", "CW", "4"), Ok(2)),
            (("K1ABC", "US", "20M", "SSB", "5"), Ok(3)),
            (("VK2ABC", "Australia", "20M", "CW", "6"), Ok(3)),
            (("VK7ABC", "Australia", "20M", "CW", "7"), Ok(3)),
            (("SM1ABC", "Sweden", "20M", "CW", "8"), Ok(2)),
            (("SM5ABC", "Sweden", "20M", "CW", "9"), Ok(2)),
        ]),
        (21, 8, 168)
    );
}

#[test]
fn four_states_sprint_and_mini_test() {
    let entry = Entry::new("Four States QRP Group Second Sunday Sprint", "US", "MO 123");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "40M", "CW", "CT 456"), Ok(2)),
            (("K1ABC", "US", "40M", "SSB", "CT 456"), Ok(2)),
            (("K2ABC", "US", "40M", "CW", "NY 5W"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "F 500MW"), Ok(1)),
        ]),
        (6, 0, 6)
    );

    let mut entry = Entry::new("Mini-Test CW (Wednesdays)", "Russia", "1");
    let mut session = entry.session();
    for (time, call, band) in [
        ("1705", "RA3LBC", "40M"),
        ("1715", "RA3LBC", "40M"),
        ("1716", "R3AAB", "40M"),
        ("1801", "RA3LBC", "80M"),
    ] {
        entry.time = time;
        session.add(entry.qso((call, "Russia", band, "CW", "1")));
    }
    // 3 contacts with 2 stations, and 1 with 1.
    assert_eq!(session.score().total, 7);
    entry.time = "1701";
    let early = session.check(&entry.qso(("RA3LBC", "Russia", "80M", "CW", "1")));
    assert!(early.not_counted.unwrap().contains("1800"));
}

#[test]
fn vhf_contests_of_russia_turkiye_and_hungary() {
    let ural = Entry::new("Ural Cup", "Asiatic Russia", "1 MO04OK").at("1405");
    assert_eq!(
        ural.scores(&[
            // The next small square east, some 5 km away.
            (("UA9ABC", "Asiatic Russia", "2M", "FM", "1 MO04PK"), Ok(5)),
            (
                ("UA9ABC", "Asiatic Russia", "70CM", "SSB", "1 MO04PK"),
                Ok(10)
            ),
            (
                ("UA9ABC", "Asiatic Russia", "23CM", "CW", "1 MO04PK"),
                Ok(20)
            ),
            (
                ("UA9ABC", "Asiatic Russia", "3CM", "CW", "1 MO04PK"),
                Ok(30)
            ),
        ]),
        (65, 0, 65)
    );

    // The sponsor's own example of 152 km.
    let ta = Entry::new("TA VHF/UHF Contest", "Türkiye", "1 KN90UX");
    assert_eq!(
        ta.scores(&[
            (("TA7ABC", "Türkiye", "2M", "SSB", "1 KN80XP"), Ok(608)),
            (("TA7ABC", "Türkiye", "70CM", "FM", "1 KN80XP"), Ok(456)),
            (("TA7ABC", "Türkiye", "6M", "CW", "1 KN80XP"), Ok(456)),
        ]),
        (1520, 0, 1520)
    );

    let mut ob = Entry::new("Hungarian VHF Championship (URH-OB)", "Hungary", "1 JN97LN");
    let mut session = ob.session();
    for (time, call, mode) in [
        ("0805", "HA1ABC", "SSB"),
        ("0815", "HA1ABC", "SSB"),
        ("0905", "HA1ABC", "CW"),
        ("1005", "HA1ABC", "CW"),
        ("1006", "HA1ABC", "SSB"),
    ] {
        ob.time = time;
        session.add(ob.qso((call, "Hungary", "2M", mode, "1 JN97LN")));
    }
    // 200 by one station, 100 by one, and 200 by one in two modes.
    assert_eq!(session.score().total, 200 + 100 + 400);
    ob.time = "0855";
    let between = session.check(&ob.qso(("HA2ABC", "Hungary", "2M", "SSB", "1 JN97LN")));
    assert!(between.not_counted.unwrap().contains("0849"));
}

#[test]
fn uksmg_marathon_counts_squares() {
    let entry = Entry::new("UKSMG Winter Marathon, legacy modes", "England", "IO91");
    assert_eq!(
        entry.scores(&[
            (("F5ABC", "France", "6M", "SSB", "JN18"), Ok(0)),
            (("F5ABD", "France", "6M", "CW", "JN18"), Ok(0)),
            (("DL1ABC", "Germany", "6M", "CW", "JO62"), Ok(0)),
        ]),
        (0, 0, 2)
    );
}

#[test]
fn nzart_vhf_contests_score_by_a_table() {
    let entry = Entry::new("NZART VHF DX Weekend Contest", "New Zealand", "1 RF80AA");
    assert_eq!(
        entry.scores(&[
            // The same square, and one 1 degree north: 111 km.
            (("ZL3ABC", "New Zealand", "2M", "SSB", "1 RF80AA"), Ok(1)),
            (("ZL3ABD", "New Zealand", "2M", "FM", "1 RF81AA"), Ok(7)),
            (("ZL3ABD", "New Zealand", "70CM", "CW", "1 RF81AA"), Ok(10)),
            // A machine mode is worth half as much again: 1.5 rounds up.
            (("ZL3ABE", "New Zealand", "2M", "RTTY", "1 RF80AA"), Ok(2)),
            (("ZL3ABD", "New Zealand", "33CM", "CW", "1 RF81AA"), Ok(33)),
            (("ZL3ABD", "New Zealand", "23CM", "CW", "1 RF81AA"), Ok(22)),
            (("ZL3ABD", "New Zealand", "3CM", "CW", "1 RF81AA"), Ok(111)),
        ]),
        (186, 0, 186)
    );
    // The second day is another period.
    let mut session = entry.session();
    let qso = ("ZL3ABC", "New Zealand", "2M", "SSB", "1 RF80AA");
    let first = on_day(&entry, qso, 2, "0500");
    session.add(first);
    assert!(session.check(&on_day(&entry, qso, 2, "0900")).dupe);
    assert!(!session.check(&on_day(&entry, qso, 2, "1900")).dupe);
}

/// A series on 20 m at 10:28 UTC, on the day of `on_day(.., 2, ..)`.
fn series(call: &str, sent: bool, number: u32, lines: &[&str]) -> QtcSeries {
    QtcSeries {
        id: i64::from(number),
        contest_id: "DARC-WAEDC-CW".into(),
        call: call.into(),
        sent,
        date: UtcDate::parse_adif("20270102").unwrap(),
        time: UtcTime::parse_adif("102800").unwrap(),
        freq_hz: Some(14_011_000),
        band: Some(Band::M20),
        mode: "CW".into(),
        number,
        lines: lines
            .iter()
            .map(|l| QtcLine::read(l, None).unwrap())
            .collect(),
    }
}

#[test]
fn wae_goes_between_europe_and_the_others() {
    let us = Entry::new("WAE DX Contest, CW", "US", "1");
    assert_eq!(
        us.scores(&[
            (("DL1ABC", "Germany", "80M", "CW", "1"), Ok(1)),
            (("DL1ABC", "Germany", "40M", "CW", "2"), Ok(1)),
            (("DL1ABC", "Germany", "20M", "CW", "3"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "4"), Ok(1)),
            (("JA1ABC", "Japan", "20M", "CW", "5"), Ok(0)),
        ]),
        // Four, three, and twice two.
        (4, 4 + 3 + 2 + 2, 44)
    );
    let german = Entry::new("WAE DX Contest, CW", "Germany", "1");
    assert_eq!(
        german.scores(&[
            (("K1ABC", "US", "80M", "CW", "1"), Ok(1)),
            (("W1ABC", "US", "80M", "CW", "2"), Ok(1)),
            (("K1ABC/3", "US", "80M", "CW", "2"), Ok(1)),
            (("VO1ABC", "Canada", "40M", "CW", "2"), Ok(1)),
            (("VE1ABC", "Canada", "40M", "CW", "2"), Ok(1)),
            (("7M4ABC", "Japan", "20M", "CW", "2"), Ok(1)),
            (("JR4ABC", "Japan", "20M", "CW", "2"), Ok(1)),
            (("XE1ABC", "Mexico", "20M", "CW", "2"), Ok(1)),
            (("XE2ABC", "Mexico", "20M", "CW", "2"), Ok(1)),
            (("F5ABC", "France", "20M", "CW", "2"), Ok(0)),
        ]),
        // Areas 1 and 3, area 1, area 4 and Mexico.
        (9, 4 + 4 + 3 + 2 + 2, 135)
    );
    // In RTTY everybody works everybody.
    let rtty = Entry::new("WAE DX Contest, RTTY", "Germany", "1");
    assert_eq!(
        rtty.scores(&[
            (("F5ABC", "France", "20M", "RTTY", "1"), Ok(1)),
            (("K1ABC", "US", "20M", "RTTY", "1"), Ok(1)),
        ]),
        (2, 4, 8)
    );
}

#[test]
fn wae_qtcs_bring_a_point_each_and_ten_with_one_station() {
    let entry = Entry::new("WAE DX Contest, CW", "US", "1");
    let mut session = entry.session();
    let calls = [
        "DL1ABC", "F5ABC", "G3ABC", "I2ABC", "EA1ABC", "OK1ABC", "SP1ABC", "SM1ABC", "OH1ABC",
        "LA1ABC", "PA1ABC", "ON4ABC", "HA1ABC",
    ];
    for (minute, call) in calls.iter().enumerate() {
        let number = if minute == 12 { "000" } else { "8" };
        let contact = (*call, "Germany", "20M", "CW", number);
        session.add(on_day(&entry, contact, 2, &format!("10{minute:02}")));
    }
    // Not the station itself, and ten at most, the oldest first.
    let offer = session.qtc_offer("dl1abc");
    assert_eq!(offer.len(), 10);
    assert_eq!(
        (offer[0].time.as_str(), offer[0].call.as_str()),
        ("1001", "F5ABC")
    );
    assert_eq!((session.qtc_left("DL1ABC"), session.next_qtc()), (10, 1));

    let before = session.score();
    let mut first = series("DL1ABC", true, 1, &["1001 F5ABC 8"]);
    first.lines = offer[..7].to_vec();
    assert_eq!(session.qtc_problem(&first), None);
    session.add_qtc(first.clone());
    let after = session.score();
    assert_eq!((after.points, after.qtcs), (before.points, 7));
    assert_eq!(after.total, before.total + 7 * before.multipliers as i64);
    assert_eq!((session.qtc_left("DL1ABC"), session.next_qtc()), (3, 2));
    assert_eq!(session.qtc_offer("DL1ABC").len(), 3);
    // A correction does not stand in its own way.
    assert_eq!(session.qtc_problem(&first), None);

    // A contact without a number makes no QTC.
    let next = session.qtc_offer("F5ABC");
    assert_eq!(next[0].call, "DL1ABC");
    assert!(next.iter().all(|l| l.call != "HA1ABC"));
    let again = session.qtc_problem(&series("F5ABC", true, 2, &["1002 G3ABC 08"]));
    assert!(again.unwrap().contains("reported already"));
    let four = [
        "1100 K1ABC 1",
        "1101 K1ABD 2",
        "1102 K1ABE 3",
        "1103 K1ABF 4",
    ];
    let many = session.qtc_problem(&series("DL1ABC", true, 2, &four));
    assert!(many.unwrap().contains("3 more"));
    let own = session.qtc_problem(&series("G3ABC", true, 2, &["1002 G3ABC 8"]));
    assert!(own.unwrap().contains("own contact"));
}

#[test]
fn pa_beker_counts_regions_of_the_netherlands_on_each_band() {
    for (mode, other) in [("CW", "SSB"), ("SSB", "CW")] {
        let entry = Entry::new(&format!("PA-Beker Contest, {mode}"), "Netherlands", "R01");
        assert_eq!(
            entry.scores(&[
                (("PA1ABC", "Netherlands", "80M", mode, "R05"), Ok(1)),
                (("PA2ABC", "Netherlands", "80M", mode, "05"), Ok(1)),
                (("PA1ABC", "Netherlands", "80M", mode, "R05"), Err("dupe")),
                (("PA1ABC", "Netherlands", "40M", mode, "R05"), Ok(1)),
                (
                    ("PA3ABC", "Netherlands", "40M", other, "R07"),
                    Err("does not count")
                ),
                (
                    ("DL1ABC", "Germany", "40M", mode, "R07"),
                    Err("Netherlands")
                ),
            ]),
            (3, 2, 6)
        );
    }
}

#[test]
fn sarl_hf_contests_add_two_points_for_each_call_area_on_each_band() {
    for (name, mode) in [("Phone", "SSB"), ("Digital", "FT8"), ("CW", "CW")] {
        let entry = Entry::new(&format!("SARL HF {name} Contest"), "South Africa", "1");
        // Areas 1 and 6, Namibia, area 8 and the rest of the world on 40 m,
        // and area 1 on 20 m.
        assert_eq!(
            entry.scores(&[
                (("ZS1ABC", "South Africa", "40M", mode, "1"), Ok(1)),
                (("ZS6ABC", "South Africa", "40M", mode, "1"), Ok(1)),
                (("ZR6ABC", "South Africa", "40M", mode, "2"), Ok(1)),
                (("V51ABC", "Namibia", "40M", mode, "3"), Ok(1)),
                (("7P8ABC", "Lesotho", "40M", mode, "4"), Ok(1)),
                (("A25ABC", "Botswana", "40M", mode, "5"), Ok(1)),
                (("K1ABC", "US", "40M", mode, "6"), Ok(1)),
                (("G3ABC", "England", "40M", mode, "7"), Ok(1)),
                (("ZS1ABC", "South Africa", "40M", mode, "8"), Err("dupe")),
                (("ZS1ABC", "South Africa", "20M", mode, "9"), Ok(1)),
            ]),
            (9, 0, 21)
        );
    }
}

#[test]
fn sarl_field_day_reads_the_class_and_the_province() {
    let name = "SARL National Field Day";
    assert_eq!(
        Entry::new(name, "South Africa", "1CNC").scores(&[
            (("ZS6ABC", "South Africa", "40M", "SSB", "3ANW"), Ok(6)),
            (("ZS1ABC", "South Africa", "40M", "SSB", "1GWC"), Ok(3)),
            (("ZS1ABC", "South Africa", "40M", "CW", "1GWC"), Ok(3)),
            (("7P8ABC", "Lesotho", "20M", "SSB", "1GLS"), Ok(3)),
            (("K1ABC", "US", "20M", "SSB", "1GDX"), Ok(1)),
        ]),
        (16, 8, 128)
    );
    assert_eq!(
        Entry::new(name, "South Africa", "1GWC").scores(&[
            (("ZS6ABC", "South Africa", "40M", "SSB", "3ANW"), Ok(3)),
            (("ZS6ABD", "South Africa", "40M", "SSB", "1GNW"), Ok(1)),
            (("K1ABC", "US", "20M", "SSB", "1GDX"), Ok(1)),
        ]),
        (5, 4, 20)
    );
}

#[test]
fn sarl_vhf_uhf_multiplies_the_kilometres_of_each_band_by_its_squares() {
    let entry = Entry::new("SARL VHF/UHF FM Mode Contest", "South Africa", "KG33XX");
    let (two, seventy) = ("2M", "70CM");
    assert_eq!(
        entry.scores(&[
            (("ZS6ABC", "South Africa", two, "FM", "KG44AA"), Ok(9)),
            (("ZS6ABD", "South Africa", two, "FM", "KG46AA"), Ok(227)),
            (("ZS6ABC", "South Africa", seventy, "FM", "KG44AA"), Ok(9)),
            (("K1ABC", "US", two, "FM", "FN31AA"), Err("South Africa")),
        ]),
        (245, 3, 481)
    );
}

#[test]
fn sarl_club_contests_add_points_for_grid_squares_and_clubs() {
    for (day, band) in [
        ("Wednesday 80", "80M"),
        ("Saturday 40", "40M"),
        ("Saturday 20", "20M"),
    ] {
        let name = format!("SARL {day} m Club Contest");
        let entry = Entry::new(&name, "South Africa", "ANN 6WR KG33");
        // 15 for the contacts, two squares and two clubs. The United States
        // is outside the region.
        assert_eq!(
            entry.scores(&[
                (
                    ("ZS1ABC", "South Africa", band, "SSB", "BOB 1CT JF96"),
                    Ok(2)
                ),
                (
                    ("ZS6ABC", "South Africa", band, "CW", "CAROL 6TJ KG33"),
                    Ok(4)
                ),
                (
                    ("ZS6ABD", "South Africa", band, "RTTY", "DAVE NONE KG33"),
                    Ok(5)
                ),
                (("K1ABC", "US", band, "CW", "ED NONE FN31"), Ok(4)),
            ]),
            (15, 0, 21)
        );
    }
}

#[test]
fn sarl_contests_say_what_is_wrong_with_an_exchange() {
    for (name, band, sent, wrong) in [
        ("SARL National Field Day", "20M", "1CNC", "1XDX"),
        (
            "SARL Wednesday 80 m Club Contest",
            "80M",
            "ANN 6WR KG33",
            "FAY 6XX KG33",
        ),
        ("SARL YL QSO Party", "40M", "YL", "XX"),
    ] {
        let entry = Entry::new(name, "South Africa", sent);
        let mut session = entry.session();
        let seen = session.log(entry.qso(("ZS6ABC", "South Africa", band, "SSB", wrong)));
        assert!(seen.exchange.is_some(), "{name}");
    }
}

#[test]
fn sarl_parties_on_80_and_160_metres() {
    let entry = Entry::new("SARL 80 m QSO Challenge", "South Africa", "ANN");
    assert_eq!(
        entry.scores(&[
            (("ZS1ABC", "South Africa", "80M", "SSB", "BOB"), Ok(10)),
            (("ZS6ABC", "South Africa", "80M", "SSB", "CAROL"), Ok(10)),
            (("V51ABC", "Namibia", "80M", "SSB", "DAVE"), Ok(15)),
            (("7P8ABC", "Lesotho", "80M", "SSB", "ED"), Ok(15)),
            (("A25ABC", "Botswana", "80M", "SSB", "FAY"), Ok(15)),
            (("K1ABC", "US", "80M", "SSB", "GUY"), Ok(15)),
        ]),
        (80, 6, 480)
    );
    let entry = Entry::new("SARL Top Band QSO Party", "South Africa", "KG33");
    assert_eq!(
        entry.scores(&[
            (("ZS6ABC", "South Africa", "160M", "SSB", "KG43"), Ok(2)),
            (("ZS6ABC", "South Africa", "160M", "CW", "KG43"), Ok(2)),
            (("ZS6ABC", "South Africa", "160M", "FT8", ""), Ok(2)),
            (("ZS6ABC", "South Africa", "160M", "RTTY", ""), Err("dupe")),
        ]),
        (6, 0, 8)
    );
}

#[test]
fn africa_ft4_pays_for_stations_in_africa() {
    let name = "Africa FT4 DX Contest";
    assert_eq!(
        Entry::new(name, "South Africa", "KG33").scores(&[
            (("ZS6ABC", "South Africa", "20M", "FT4", "KG43"), Ok(4)),
            (("7P8ABC", "Lesotho", "20M", "FT4", ""), Ok(6)),
            (("K1ABC", "US", "20M", "FT4", "FN31"), Ok(1)),
            (("ZS6ABC", "South Africa", "20M", "FT8", "KG43"), Err("FT8")),
        ]),
        (11, 0, 11)
    );
    assert_eq!(
        Entry::new(name, "US", "FN31").scores(&[
            (("ZS6ABC", "South Africa", "20M", "FT4", "KG43"), Ok(4)),
            (("K1ABC", "US", "20M", "FT4", "FN31"), Err("Africa")),
        ]),
        (4, 0, 4)
    );
}

#[test]
fn zs_qso_parties_pay_by_province_and_for_the_clubs() {
    for (party, home, club, near) in [
        ("ZS1", "WC", "ZS1CT", "ZS1ABC"),
        ("ZS2", "EC", "ZS2PE", "ZS2ABC"),
    ] {
        let name = format!("{party} QSO Party");
        assert_eq!(
            Entry::new(&name, "South Africa", home).scores(&[
                ((near, "South Africa", "40M", "SSB", home), Ok(1)),
                (("ZS6ABC", "South Africa", "40M", "SSB", "GP"), Ok(2)),
                ((club, "South Africa", "40M", "CW", home), Ok(5)),
                ((near, "South Africa", "40M", "CW", home), Err("dupe")),
            ]),
            (8, 0, 8)
        );
        assert_eq!(
            Entry::new(&name, "South Africa", "GP").scores(&[
                ((near, "South Africa", "40M", "SSB", home), Ok(2)),
                (("ZS6ABC", "South Africa", "40M", "SSB", "GP"), Ok(1)),
                (("7P8ABC", "Lesotho", "40M", "SSB", "LS"), Ok(1)),
            ]),
            (4, 0, 4)
        );
    }
    assert_eq!(
        Entry::new("ZS3 QSO Party", "South Africa", "UPINGTON NC").scores(&[
            (
                ("ZS3ABC", "South Africa", "40M", "SSB", "KIMBERLEY NC"),
                Ok(1)
            ),
            (
                ("ZS6ABC", "South Africa", "40M", "SSB", "PRETORIA GP"),
                Ok(2)
            ),
            (
                ("ZR3VDK", "South Africa", "40M", "SSB", "BRITSTOWN NC"),
                Ok(5)
            ),
        ]),
        (8, 0, 8)
    );
    // A contact in CW brings five points, and a station counts in each mode.
    assert_eq!(
        Entry::new("ZS4 QSO Party", "South Africa", "GP").scores(&[
            (("ZS4ABC", "South Africa", "40M", "SSB", "FS"), Ok(2)),
            (("ZS4ABC", "South Africa", "40M", "CW", "FS"), Ok(5)),
            (("ZS6ABC", "South Africa", "40M", "SSB", "GP"), Ok(1)),
        ]),
        (8, 0, 8)
    );
    // A station in KwaZulu-Natal sends its town.
    let name = "ZS5 QSO Party";
    assert_eq!(
        Entry::new(name, "South Africa", "DURBAN").scores(&[
            (("ZS5ABC", "South Africa", "40M", "SSB", "HOWICK"), Ok(1)),
            (("ZS6ABC", "South Africa", "40M", "SSB", "GP"), Ok(2)),
            (("ZS5D", "South Africa", "40M", "SSB", "DURBAN"), Ok(5)),
        ]),
        (8, 0, 8)
    );
    assert_eq!(
        Entry::new(name, "South Africa", "GP").scores(&[
            (("ZS5ABC", "South Africa", "40M", "SSB", "HOWICK"), Ok(2)),
            (("ZS6ABC", "South Africa", "40M", "SSB", "WC"), Ok(1)),
        ]),
        (3, 0, 3)
    );
}

#[test]
fn sarl_parties_for_the_young_the_new_and_yls() {
    let zs = "South Africa";
    let youth = "SARL Youth QSO Party";
    assert_eq!(
        Entry::new(youth, zs, "26").scores(&[
            (("ZS1ABC", zs, "40M", "SSB", "14"), Ok(5)),
            (("ZS2ABC", zs, "40M", "CW", "27"), Ok(3)),
        ]),
        (8, 0, 8)
    );
    assert_eq!(
        Entry::new(youth, zs, "60").scores(&[
            (("ZS1ABC", zs, "40M", "SSB", "14"), Ok(3)),
            (("ZS2ABC", zs, "40M", "SSB", "71"), Ok(1)),
        ]),
        (4, 0, 4)
    );
    let party = "SARL YL QSO Party";
    assert_eq!(
        Entry::new(party, zs, "YL").scores(&[
            (("ZS1ABC", zs, "40M", "SSB", "YL"), Ok(6)),
            (("ZS2ABC", zs, "40M", "SSB", "OM"), Ok(3)),
            (("7P8ABC", "Lesotho", "40M", "SSB", "OM"), Ok(7)),
            (("V51ABC", "Namibia", "40M", "SSB", "YL"), Ok(10)),
        ]),
        (26, 0, 26)
    );
    assert_eq!(
        Entry::new(party, zs, "OM").scores(&[
            (("ZS1ABC", zs, "40M", "SSB", "YL"), Ok(3)),
            (("ZS2ABC", zs, "40M", "SSB", "OM"), Ok(2)),
        ]),
        (5, 0, 5)
    );
    let new = |sent| Entry::new("SARL Newbie QSO Party", zs, sent);
    assert_eq!(
        new("KG33 A").scores(&[
            (("ZS1ABC", zs, "40M", "SSB", "JF96 ZULU"), Ok(10)),
            (("ZS2ABC", zs, "40M", "SSB", "KF26 A"), Ok(20)),
            (("ZS3ABC", zs, "40M", "SSB", "JG82 BRAVO"), Ok(15)),
        ]),
        (45, 0, 45)
    );
    assert_eq!(
        new("KG33 Z").scores(&[
            (("ZS1ABC", zs, "40M", "SSB", "JF96 E"), Ok(3)),
            (("ZS2ABC", zs, "40M", "SSB", "KF26 A"), Ok(12)),
            (("ZS3ABC", zs, "40M", "SSB", "JG82 B"), Ok(11)),
        ]),
        (26, 0, 26)
    );
}

#[test]
fn qrp_arci_contests_pay_five_points_for_a_member() {
    for name in [
        "Fall QSO Party",
        "Spring QSO Party",
        "Hoot Owl Shootout Sprint",
        "Summer Homebrew Sprint",
        "Holiday Spirits Homebrew Sprint",
    ] {
        let entry = Entry::new(&format!("QRP ARCI {name}"), "US", "NH 5W");
        assert_eq!(
            entry.scores(&[
                (("K1ABC", "US", "40M", "CW", "MA 1234"), Ok(5)),
                (("K2ABC", "US", "40M", "CW", "NJ 5W"), Ok(2)),
                (("DL1ABC", "Germany", "40M", "CW", "DL 0.5W"), Ok(4)),
                (("K1ABC", "US", "40M", "CW", "MA 1234"), Err("dupe")),
                (("K1ABC", "US", "20M", "CW", "MA 1234"), Ok(5)),
            ]),
            (16, 4, 64),
            "{name}"
        );
    }
    let entry = Entry::new("QRP ARCI Top Band Sprint", "US", "NH 5W");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "160M", "CW", "MA 1234"), Ok(5)),
            (("K1ABC", "US", "160M", "SSB", "MA 1234"), Ok(5)),
            (("K2ABC", "US", "160M", "CW", "NJ 500MW"), Ok(2)),
        ]),
        (12, 3, 36)
    );
}

#[test]
fn michigan_qrp_multiplies_each_band_by_itself() {
    let entry = Entry::new("Michigan QRP Club Labor Day Sprint", "US", "NH 5W");
    // 16 points by 3 on 40 m, 5 by 1 on 20 m, and 25 for the club.
    assert_eq!(
        entry.scores(&[
            (("K8ABC", "US", "40M", "CW", "MI 99"), Ok(5)),
            (("K2ABC", "US", "40M", "CW", "NJ 5W"), Ok(2)),
            (("DL1ABC", "Germany", "40M", "CW", "DL 5W"), Ok(4)),
            (("WQ8RP", "US", "40M", "CW", "MI 1"), Ok(5)),
            (("K8ABC", "US", "20M", "CW", "MI 99"), Ok(5)),
        ]),
        (21, 4, 78)
    );
}

#[test]
fn sp_old_timers_add_up_the_years() {
    let entry = Entry::new("SP Old Timers Club Contest", "Poland", "30");
    // 137 years, 25 for each contact with a member and 100 for the club.
    assert_eq!(
        entry.scores(&[
            (("SP1ABC", "Poland", "80M", "CW", "27"), Ok(27)),
            (("SP2ABC", "Poland", "80M", "SSB", "45OT"), Ok(45)),
            (("SP2ABC", "Poland", "80M", "CW", "45OT"), Ok(45)),
            (("SP0OTC", "Poland", "80M", "SSB", "20OT"), Ok(20)),
        ]),
        (137, 0, 312)
    );
}

#[test]
fn world_wide_award_counts_its_stations_every_day() {
    let entry = Entry::new("World Wide Award", "US", "");
    assert_eq!(
        entry.scores(&[
            (("DA0WWA", "Germany", "40M", "CW", ""), Ok(10)),
            (("DA0WWA", "Germany", "40M", "SSB", ""), Ok(5)),
            (("DA0WWA", "Germany", "40M", "FT8", ""), Ok(2)),
            (("DA0WWA", "Germany", "20M", "RTTY", ""), Ok(5)),
            (("DA0WWA", "Germany", "15M", "PSK", ""), Ok(5)),
            (("N1W", "US", "40M", "SSB", ""), Ok(5)),
            (("DA0WWA", "Germany", "40M", "CW", ""), Err("dupe")),
            (("K1ABC", "US", "40M", "CW", ""), Err("special stations")),
        ]),
        (32, 0, 32)
    );
    let mut session = entry.session();
    let contact = ("DA0WWA", "Germany", "40M", "CW", "");
    session.log(on_day(&entry, contact, 2, "2359"));
    assert!(!session.log(on_day(&entry, contact, 3, "0001")).dupe);
}

#[test]
fn thirteen_colonies_counts_stations_and_not_contacts() {
    let entry = Entry::new("13 Colonies Special Event", "US", "NH");
    assert_eq!(
        entry.scores(&[
            (("K2A", "US", "40M", "SSB", "NY"), Ok(0)),
            (("K2A", "US", "20M", "CW", "NY"), Ok(0)),
            (("K2B", "US", "40M", "SSB", "VA"), Ok(0)),
            (("GB13COL", "England", "20M", "SSB", ""), Ok(0)),
            (("K1ABC", "US", "40M", "SSB", "MA"), Err("13 colonies")),
        ]),
        (0, 0, 3)
    );
}

#[test]
fn log_de_argentina_adds_its_two_modes() {
    let entry = Entry::new("40m Log de Argentina", "Mexico", "EK09");
    // 30 points by 2 squares in SSB, and 10 by 1 in FT4.
    assert_eq!(
        entry.scores(&[
            (("LU1ABC", "Brazil", "40M", "SSB", "GF05"), Ok(10)),
            (("LU2ABC", "Brazil", "40M", "SSB", "GF05"), Ok(10)),
            (("LU3ABC", "Brazil", "40M", "SSB", "FF78"), Ok(10)),
            (("LU1ABC", "Brazil", "40M", "FT4", "GF05"), Ok(10)),
            (("LU1ABC", "Brazil", "40M", "FT8", "GF05"), Err("FT8")),
        ]),
        (40, 2, 70)
    );
}

#[test]
fn worked_all_britain_counts_squares_and_countries_on_each_band() {
    let entry = Entry::new("Worked All Britain DX Contest", "US", "001");
    // 20 points by 3 squares and 2 countries.
    assert_eq!(
        entry.scores(&[
            (("G3ABC", "England", "40M", "SSB", "001 SP87"), Ok(5)),
            (("G3ABD", "England", "40M", "SSB", "002 TQ12"), Ok(5)),
            (("DL1ABC", "Germany", "40M", "SSB", "003"), Ok(5)),
            (("G3ABC", "England", "40M", "SSB", "001 SP87"), Err("dupe")),
            (("G3ABC/M", "England", "20M", "SSB", "004 SP87"), Ok(5)),
        ]),
        (20, 6, 120)
    );
    let entry = Entry::new("Worked All Britain 144 MHz Phone Contest", "England", "001");
    assert_eq!(
        entry.scores(&[
            // A mobile station counts again from another square.
            (("G3ABC/M", "England", "2M", "SSB", "001 SP87"), Ok(5)),
            (("G3ABC/M", "England", "2M", "SSB", "009 SP88"), Ok(5)),
            (("G3ABC/M", "England", "2M", "SSB", "010 SP88"), Err("dupe")),
            (("G3ABD", "England", "2M", "FM", "001 SP87"), Err("FM")),
        ]),
        (10, 3, 30)
    );
}

#[test]
fn moon_contest_pays_a_point_a_kilometre_in_three_modes() {
    for (name, band) in [
        ("145 MHz", "2M"),
        ("435 MHz", "70CM"),
        ("50 MHz", "6M"),
        ("1.3 GHz", "23CM"),
    ] {
        let entry = Entry::new(&format!("MOON Contest, {name}"), "Czechia", "001 JN78HP");
        assert_eq!(
            entry.scores(&[
                (("OK1ABC", "Czechia", band, "SSB", "001 JN78HP"), Ok(1)),
                (("OK1ABC", "Czechia", band, "FM", "002 JN78HP"), Err("dupe")),
                (("OK1ABC", "Czechia", band, "CW", "003 JN78HP BRNO"), Ok(1)),
                (("OK1ABC", "Czechia", band, "PSK", "004 JN78HP"), Ok(1)),
                // The sponsor's own example gives 341 km.
                (("DL1ABC", "Germany", band, "SSB", "001 JO71AQ"), Ok(341)),
            ]),
            (344, 0, 344),
            "{name}"
        );
    }
}

#[test]
fn serbian_cw_club_counts_members_again_every_half_hour() {
    let entry = Entry::new("Serbian CW Club Short Wave Contest", "Serbia", "001");
    let mut session = entry.session();
    let on =
        |call, exchange, time| on_day(&entry, (call, "Serbia", "80M", "CW", exchange), 1, time);
    session.log(on("YU1ABC", "M12", "1705"));
    session.log(on("YU1ABD", "001", "1706"));
    assert!(session.log(on("YU1ABC", "M12", "1729")).dupe);
    assert!(!session.log(on("YU1ABC", "M12", "1730")).dupe);
    // Two members' contacts at nine and one at three, by two multipliers.
    assert_eq!(session.score().total, 42);
}

#[test]
fn vidovdan_adds_its_two_periods() {
    let entry = Entry::new("Vidovdan Contest", "US", "001 NY");
    // CW: 9 points by BG and three for the organizer. SSB: 4 by 1.
    assert_eq!(
        entry.scores(&[
            (("YU1ABC", "Serbia", "80M", "CW", "001 BG"), Ok(3)),
            (("YU1ADO", "Serbia", "80M", "CW", "VD"), Ok(3)),
            (("DL1ABC", "Germany", "80M", "CW", "002 NY"), Ok(3)),
            (("YU1ABC", "Serbia", "80M", "SSB", "010 BG"), Ok(2)),
            (("DL1ABC", "Germany", "80M", "SSB", "011 NY"), Ok(2)),
        ]),
        (13, 5, 40)
    );
}

#[test]
fn feld_hell_sprint_pays_for_members_and_low_power() {
    let entry = Entry::new("Feld Hell Club Sprint", "US", "NONUM NH FN42");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "40M", "HELL", "FH123 MA FN42"), Ok(3)),
            (("K2ABC", "US", "40M", "HELL", "FH99 NJ FN20 QRP"), Ok(5)),
            (("K3ABC", "US", "40M", "HELL", "NONUM PA FN20 QRP"), Ok(3)),
            (("DL1ABC", "Germany", "20M", "HELL", "NONUM DL JO50"), Ok(1)),
            (("K1ABC", "US", "20M", "HELL", "FH123 MA FN42"), Ok(3)),
            (("K1ABC", "US", "20M", "RTTY", "FH123 MA FN42"), Err("RTTY")),
        ]),
        (15, 4, 60)
    );
}

#[test]
fn kids_day_takes_a_station_again_with_another_operator() {
    let entry = Entry::new("ARRL Kids Day", "US", "ANN 9 NH BLUE");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "20M", "SSB", "BOB 10 MA RED"), Ok(1)),
            (("K2ABC", "US", "20M", "SSB", "EVE 8 NJ GREEN"), Ok(1)),
            (("K1ABC", "US", "20M", "SSB", "SUE 7 MA PINK"), Ok(1)),
        ]),
        (3, 0, 3)
    );
}

#[test]
fn italian_contests_count_provinces_and_sections_in_each_mode() {
    let entry = Entry::new("ARI 40/80 Contest", "Italy", "BO");
    assert_eq!(
        entry.scores(&[
            (("IK1ABC", "Italy", "40M", "CW", "TO"), Ok(3)),
            (("IK1ABC", "Italy", "40M", "RTTY", "TO"), Ok(2)),
            (("IK1ABC", "Italy", "40M", "SSB", "TO"), Ok(1)),
            (("IK1ABC", "Italy", "40M", "SSB", "TO"), Err("dupe")),
            (("IS0ABC", "Sardinia", "80M", "SSB", "CA"), Ok(1)),
            (("DL1ABC", "Germany", "80M", "SSB", "MI"), Err("Italy")),
        ]),
        (7, 4, 28)
    );
    let entry = Entry::new("ARI Section Contest", "Italy", "L01");
    assert_eq!(
        entry.scores(&[
            (("IK1ABC", "Italy", "40M", "CW", "P01"), Ok(1)),
            (("IK1ABC", "Italy", "80M", "SSB", "P01"), Ok(2)),
            (("IK0ABC", "Italy", "160M", "CW", "R01"), Ok(3)),
            (("IK0ABC", "Italy", "10M", "SSB", "R01"), Ok(4)),
            (("IK0ABD", "Italy", "10M", "SSB", "R01"), Ok(4)),
        ]),
        (14, 4, 56)
    );
    let entry = Entry::new("CQ Bande Basse Italia", "Italy", "BA");
    assert_eq!(
        entry.scores(&[
            (("IK1ABC", "Italy", "40M", "SSB", "TO"), Ok(1)),
            (("IK1ABD", "Italy", "40M", "CW", "TO"), Ok(2)),
            (("IK1ABE", "Italy", "40M", "CW", "TO 123"), Ok(10)),
            (("IQ1ABC", "Italy", "80M", "SSB", "GE"), Ok(10)),
            (("IQ0ABC", "Italy", "80M", "SSB", "RM 456"), Ok(20)),
        ]),
        (43, 4, 172)
    );
}

#[test]
fn estonian_championship_counts_other_call_areas() {
    let name = "Estonian Open HF Championship";
    let entry = Entry::new(name, "Estonia", "001");
    let mut session = entry.session();
    let on = |call, place, mode, time| on_day(&entry, (call, place, "80M", mode, "001"), 1, time);
    session.log(on("ES2ABC", "Estonia", "CW", "0501"));
    session.log(on("ES2ABC", "Estonia", "SSB", "0502"));
    session.log(on("ES5ABC/2", "Estonia", "SSB", "0503"));
    assert!(session.log(on("ES2ABC", "Estonia", "CW", "0559")).dupe);
    assert!(!session.log(on("ES2ABC", "Estonia", "CW", "0600")).dupe);
    session.log(on("OH2ABC", "Finland", "CW", "0601"));
    session.log(on("EW1ABC", "Belarus", "CW", "0602"));
    // Eight points, by the second area in each mode.
    assert_eq!(session.score().total, 16);
    let abroad = Entry::new(name, "Finland", "001");
    assert_eq!(
        abroad.scores(&[
            (("ES1ABC", "Estonia", "40M", "CW", "001"), Ok(2)),
            (("DL1ABC", "Germany", "40M", "CW", "001"), Err("Estonia")),
        ]),
        (2, 1, 2)
    );
    // The cup adds points only, again each quarter of an hour.
    let entry = Entry::new("Estonian HF Cup", "Estonia", "001");
    let mut session = entry.session();
    let on = |mode, time| on_day(&entry, ("ES2ABC", "Estonia", "80M", mode, "001"), 1, time);
    session.log(on("CW", "0801"));
    session.log(on("SSB", "0802"));
    assert!(session.log(on("SSB", "0814")).dupe);
    assert!(!session.log(on("SSB", "0815")).dupe);
    assert_eq!(session.score().total, 4);
}

#[test]
fn hungarian_championship_scores_each_round_by_itself() {
    let entry = Entry::new("Hungarian HF National Championship", "Hungary", "001");
    let mut session = entry.session();
    let on = |call, mode, time| on_day(&entry, (call, "Hungary", "80M", mode, "001"), 1, time);
    session.log(on("HA5ABC", "CW", "0701"));
    assert!(session.log(on("HA5ABC", "CW", "0709")).dupe);
    session.log(on("HA5ABC", "CW", "0710"));
    session.log(on("HA6ABC", "SSB", "0801"));
    session.log(on("HA5ABC", "CW", "0901"));
    session.log(on("HA5ABC", "SSB", "0902"));
    // 2 by 1, 1 by 1, and 2 by 2: a station counts in each mode.
    assert_eq!(session.score().total, 7);
}

#[test]
fn russian_regional_contests_take_a_station_again() {
    let entry = Entry::new("Udmurtia Championship", "Latvia", "001 KO26");
    let mut session = entry.session();
    let on =
        |call, exchange, time| on_day(&entry, (call, "Russia", "80M", "SSB", exchange), 1, time);
    session.log(on("R4WABC", "001 UD05", "1601"));
    assert!(session.log(on("R4WABC", "002 UD05", "1614")).dupe);
    session.log(on("R4WABC", "003 UD05", "1615"));
    session.log(on("R3ABC", "001 MA12", "1616"));
    session.log(on("EW1ABC", "001 KO33", "1617"));
    // 3, 3, 1 and 1, by two districts and one square.
    assert_eq!(session.score().total, 24);
    let entry = Entry::new("Primorsky HF Contest", "Asiatic Russia", "001");
    // Each new station on a band adds five points.
    assert_eq!(
        entry
            .scores(&[
                (("R0LABC", "Asiatic Russia", "80M", "SSB", "001"), Ok(1)),
                (("R0LABC", "Asiatic Russia", "80M", "CW", "002"), Ok(1)),
                (("R0LABC", "Asiatic Russia", "160M", "CW", "003"), Ok(2)),
            ])
            .2,
        14
    );
}

#[test]
fn belarus_championship_counts_years_once_a_band() {
    let entry = Entry::new("Belarus Championship", "Belarus", "78");
    assert_eq!(
        entry.scores(&[
            (("EW1ABC", "Belarus", "20M", "CW", "85"), Ok(1)),
            (("EW1ABC", "Belarus", "20M", "SSB", "85"), Ok(1)),
            (("DL1ABC", "Germany", "40M", "CW", "85"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "99"), Err("Europe")),
        ]),
        (3, 2, 6)
    );
}

#[test]
fn istra_open_counts_other_squares_in_each_half_hour() {
    let entry = Entry::new("Istra Open Contest", "Croatia", "JN65");
    let mut session = entry.session();
    let on = |call, mode, exchange, time| {
        on_day(&entry, (call, "Croatia", "40M", mode, exchange), 1, time)
    };
    session.log(on("9A1ABC", "CW", "JN65", "1301"));
    session.log(on("9A2ABC", "CW", "JN95", "1302"));
    session.log(on("9A2ABC", "SSB", "JN95", "1331"));
    session.log(on("9A2ABC", "CW", "JN95", "1401"));
    assert_eq!(session.score().total, 12);
}

#[test]
fn peace_messenger_pays_by_who_is_in_a_city() {
    let name = "World Wide Peace Messenger Contest";
    let contacts = |points: [u32; 3]| {
        [
            (("SP5ABC", "Poland", "20M", "CW", "WAR"), Ok(points[0])),
            (("S51ABC", "Slovenia", "20M", "CW", "LJA"), Ok(points[1])),
            (("K1ABC", "US", "20M", "CW", "5"), Ok(points[2])),
        ]
    };
    let outside = Entry::new(name, "Germany", "14");
    assert_eq!(outside.scores(&contacts([25, 25, 5])), (55, 2, 110));
    let inside = Entry::new(name, "Slovenia", "LJA");
    assert_eq!(inside.scores(&contacts([10, 5, 5])), (20, 2, 40));
}

#[test]
fn farroupilha_and_aram_score_by_their_rules() {
    let entry = Entry::new("Concurso Farroupilha", "Brazil", "SP");
    assert_eq!(
        entry.scores(&[
            (("PY3AA", "Brazil", "40M", "SSB", "FRP"), Ok(15)),
            (("PY2ABC", "Brazil", "40M", "SSB", "HQ"), Ok(10)),
            (("PY2ABD", "Brazil", "40M", "SSB", "YL"), Ok(5)),
            (("PY2ABE", "Brazil", "40M", "CW", "QRP"), Ok(5)),
            (("PY4ABC", "Brazil", "40M", "CW", "MG"), Ok(2)),
            (("PY4ABC", "Brazil", "40M", "SSB", "MG"), Ok(2)),
            (("PY4ABC", "Brazil", "20M", "SSB", "MG"), Ok(2)),
        ]),
        (41, 2, 82)
    );
    let entry = Entry::new("ARAM 50 MHz Contest", "Portugal", "001 IN51OQ");
    let (points, squares, total) = entry.scores(&[
        (("EA1ABC", "Spain", "6M", "SSB", "001 IN52AA"), Ok(103)),
        (("EA1ABC", "Spain", "6M", "CW", "002 IN52AA"), Err("dupe")),
    ]);
    assert_eq!((squares, total), (1, points as i64));
}

#[test]
fn italian_moonbounce_follows_the_sponsors_examples() {
    let entry = Entry::new("ARI EME Trophy", "Germany", "");
    // The sponsor's examples: five CW and 25 digital contacts.
    let score = |italian_cw: usize, italian_digital: usize, cw: usize| {
        let mut session = entry.session();
        for (mode, count, italian) in [("CW", cw, italian_cw), ("JT65", 25, italian_digital)] {
            for i in 0..count {
                let place = if i < italian { "Italy" } else { "US" };
                let area = if i < italian { "IK" } else { "K" };
                let letter = char::from(b'A' + u8::try_from(i).unwrap());
                let call: &str = format!("{area}1AB{letter}").leak();
                session.log(on_day(&entry, (call, place, "2M", mode, ""), 1, "0100"));
            }
        }
        session.score().total
    };
    assert_eq!(score(3, 0, 5), 360);
    assert_eq!(score(0, 0, 5), 45);
}

#[test]
fn russian_team_championship_counts_zones_and_teams() {
    let entry = Entry::new("Russian Radiosport Team Championship", "Germany", "28");
    assert_eq!(
        entry.scores(&[
            (("R3ABC", "Russia", "20M", "CW", "XYZ"), Ok(1)),
            (("R3ABC", "Russia", "20M", "SSB", "XYZ"), Ok(1)),
            (("DL1ABC", "Germany", "20M", "CW", "28"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "8"), Ok(3)),
            (("K1ABC", "US", "15M", "CW", "8"), Ok(3)),
        ]),
        (10, 4, 40)
    );
}

#[test]
fn polish_monthly_contests() {
    let entry = Entry::new("PGA Test", "Poland", "001EL09");
    assert_eq!(
        entry.scores(&[
            (("SP5ABC", "Poland", "80M", "CW", "034WM01"), Ok(1)),
            (("SP5ABC", "Poland", "80M", "SSB", "035WM01"), Ok(1)),
            (("SP5ABC", "Poland", "80M", "SSB", "036WM01"), Err("dupe")),
            (("DL1ABC", "Germany", "80M", "CW", "031"), Ok(1)),
            (("SP5ABD", "Poland", "80M", "CW", "034QQ01"), Err("QQ01")),
        ]),
        (4, 0, 4)
    );
    let entry = Entry::new("ARKi Polish Championship, VHF", "Poland", "001 KO02MF");
    let (points, _, total) = entry.scores(&[
        (("SP8ABC", "Poland", "2M", "CW", "001 KO11FF"), Ok(147)),
        (("SP8ABC", "Poland", "2M", "FM", "002 KO11FF"), Ok(147)),
        (("SP8ABC", "Poland", "2M", "RTTY", "003 KO11FF"), Ok(294)),
        (("SP8ABC", "Poland", "2M", "FT8", "004 KO11FF"), Ok(294)),
        (("SP8ABC", "Poland", "2M", "FT8", "005 KO11FF"), Err("dupe")),
    ]);
    assert_eq!(total, points as i64);
}

#[test]
fn nordrhein_scores_each_class_by_itself() {
    let entry = Entry::new("DARC Nordrhein Contest, HF", "Germany", "R33");
    let mut session = entry.session();
    let on = |call, band, mode, exchange, time| {
        on_day(&entry, (call, "Germany", band, mode, exchange), 1, time)
    };
    session.log(on("DL1ABC", "80M", "CW", "R01", "0801"));
    session.log(on("DL2ABC", "80M", "CW", "F12", "0802"));
    assert!(session.log(on("DL1ABC", "80M", "CW", "R01", "0803")).dupe);
    session.log(on("DL1ABC", "80M", "SSB", "R01", "0901"));
    session.log(on("DL3ABC", "80M", "SSB", "YL", "0902"));
    // A contact in the wrong hour for its mode brings nothing.
    session.log(on("DL4ABC", "80M", "CW", "R05", "0903"));
    // 2 by 1 in CW and 2 by 2 in SSB.
    assert_eq!(session.score().total, 6);
    let entry = Entry::new("DARC Nordrhein Contest, VHF", "Germany", "R33");
    let mut session = entry.session();
    let on =
        |call, exchange, time| on_day(&entry, (call, "Germany", "2M", "SSB", exchange), 1, time);
    session.log(on("DL1ABC", "R01", "1301"));
    session.log(on("DL2ABC", "DVR", "1302"));
    assert!(session.log(on("DL1ABC", "R01", "1401")).dupe);
    assert_eq!(session.score().total, 4);
}

#[test]
fn fall_sprints_pay_more_for_analog_contacts() {
    for (mhz, band) in [
        ("50", "6M"),
        ("144", "2M"),
        ("222", "1.25M"),
        ("432", "70CM"),
    ] {
        let entry = Entry::new(&format!("Fall Sprint, {mhz} MHz"), "US", "FN31");
        assert_eq!(
            entry.scores(&[
                (("K1ABC", "US", band, "SSB", "FN42"), Ok(2)),
                (("K1ABC", "US", band, "FT8", "FN42"), Err("dupe")),
                (("K2ABC", "US", band, "FT8", "FN42"), Ok(1)),
                (("K3ABC", "US", band, "CW", "FN20"), Ok(2)),
                // A rover counts again from another square.
                (("K4ABC/R", "US", band, "SSB", "FM19"), Ok(2)),
                (("K4ABC/R", "US", band, "SSB", "FM18"), Ok(2)),
            ]),
            (9, 4, 36),
            "{mhz}"
        );
    }
}

#[test]
fn dl6rai_memorial_counts_years_and_squares() {
    let entry = Entry::new("DL6RAI Memorial Contest", "Germany", "NQ");
    assert_eq!(
        entry.scores(&[
            (("DL1ABC", "Germany", "80M", "CW", "95"), Ok(1)),
            (("DL1ABC", "Germany", "80M", "SSB", "95"), Ok(1)),
            (("DL2ABC", "Germany", "80M", "SSB", "NQ"), Ok(1)),
            (("DA0BCC", "Germany", "80M", "RTTY", "05"), Ok(5)),
            (("DL1ABC", "Germany", "80M", "FT8", "JN58"), Ok(1)),
            (("DL1ABC", "Germany", "80M", "FT4", "JN58"), Err("dupe")),
            (("DL2ABC", "Germany", "80M", "PSK", "JN58"), Err("PSK")),
        ]),
        (9, 4, 36)
    );
}

#[test]
fn texas_parks_add_power_and_parks_activated_to_the_multipliers() {
    let entry = Entry::new("Texas State Parks on the Air", "US", "US-3051");
    let name = |i: usize| entry.contest.bonuses[i].name.clone();
    let claims = Claims {
        power: Some(entry.contest.power[1].name.clone()),
        bonuses: [(name(0), 2), (name(1), 1)].into(),
        ..Claims::default()
    };
    let mut rules = entry.contest.rules_claiming(EntryClass::default(), &claims);
    rules.home = entry.session().rules().home.clone();
    let mut session = ContestSession::new(rules);
    let contacts = [
        (("K1ABC", "US", "20M", "CW", "MA"), 2, false),
        (("K1ABC", "US", "20M", "FT8", ""), 1, false),
        (("K1ABC", "US", "20M", "FT4", ""), 1, false),
        (("K1ABC", "US", "20M", "FT8", ""), 0, true),
        (("K2ABC", "US", "40M", "SSB", "US-3042"), 1, false),
        // The same station in another park.
        (("K2ABC", "US", "40M", "SSB", "US3004"), 1, false),
        (("K5LRK", "US", "40M", "SSB", "US-3051"), 1, false),
    ];
    for (contact, points, dupe) in contacts {
        let seen = session.log(entry.qso(contact));
        assert_eq!(seen.dupe, dupe, "{contact:?}");
        if !dupe {
            assert_eq!(seen.points, points, "{contact:?}");
        }
    }
    // 7 points by 3 parks worked, 2 for low power and 2 activated, with 5 for
    // the host club and 50 for the parks.
    assert_eq!(session.score().multipliers, 7);
    assert_eq!(session.score().total, 7 * 7 + 55);

    let hunter = Entry::new("Texas State Parks on the Air", "US", "ID");
    assert_eq!(
        hunter.scores(&[
            (("K2ABC", "US", "40M", "SSB", "US-3042"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "MA"), Err("Texas")),
        ]),
        (1, 1, 1)
    );
}

#[test]
fn wisconsin_parks_count_parks_of_wisconsin_alone() {
    let entry = Entry::new("Wisconsin Parks on the Air", "US", "US-5579");
    assert_eq!(
        entry.scores(&[
            (("K9ABC", "US", "40M", "SSB", "US-0598"), Ok(1)),
            (("K9ABC", "US", "40M", "AM", "US0598"), Ok(1)),
            (("K9ABC", "US", "40M", "FM", "US-0598"), Ok(1)),
            (("K9ABC", "US", "40M", "SSB", "US-0598"), Err("dupe")),
            (("K5ABC", "US", "40M", "SSB", "US-3051"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", ""), Ok(1)),
        ]),
        (5, 1, 5)
    );
}

#[test]
fn qo100_sprint_pays_ten_for_a_member_in_the_mode_of_the_month() {
    // The contacts of these tests are in January, the month for SSB.
    let entry = Entry::new("QO-100 Dx Club Sprint", "Germany", "JN58");
    assert_eq!(
        entry.scores(&[
            (("F5ABC", "France", "13CM", "SSB", "JN18 123"), Ok(10)),
            (("G4ABC", "England", "13CM", "SSB", "IO91"), Ok(1)),
            (("G4ABC", "England", "13CM", "SSB", "IO92"), Err("dupe")),
            (("DL1ABC", "Germany", "13CM", "CW", "JN58"), Err("month")),
        ]),
        (11, 4, 44)
    );
}

#[test]
fn sl_testen_pays_five_for_an_sl_station() {
    let entry = Entry::new("SL-Testen, CW", "Sweden", "JO89");
    assert_eq!(
        entry.scores(&[
            (("SL0ABC", "Sweden", "80M", "CW", "1 JP70PT"), Ok(5)),
            (("SM0ABC", "Sweden", "80M", "CW", "2 JP70"), Ok(1)),
            (("SL0ABC", "Sweden", "40M", "CW", "3 JP70PT"), Ok(5)),
            (("SL0ABC", "Sweden", "40M", "CW", "4 JP70PT"), Err("dupe")),
        ]),
        (11, 2, 22)
    );
}

#[test]
fn kanagawa_counts_its_own_stations_in_two_parts() {
    let day = "20260606";
    let outside = Entry::new("All Kanagawa Contest", "Japan", "10");
    assert_eq!(
        scores_over_time(
            &outside,
            &[
                (
                    day,
                    "0601",
                    ("JA1ABC", "Japan", "20M", "CW", "110104"),
                    Ok(1)
                ),
                (
                    day,
                    "0602",
                    ("JA1ABC", "Japan", "20M", "SSB", "110104"),
                    Err("dupe")
                ),
                (
                    day,
                    "0603",
                    ("JA1ABC", "Japan", "40M", "CW", "110104"),
                    Err("Kanagawa")
                ),
                (
                    day,
                    "0604",
                    ("JA3ABC", "Japan", "20M", "CW", "25"),
                    Err("Kanagawa")
                ),
                (
                    day,
                    "1201",
                    ("JA1ABC", "Japan", "40M", "CW", "110104"),
                    Ok(1)
                ),
                (
                    day,
                    "1202",
                    ("JH1ABC", "Japan", "40M", "SSB", "1102"),
                    Ok(1)
                ),
            ]
        ),
        (3, 3, 9)
    );
    let inside = Entry::new("All Kanagawa Contest", "Japan", "11007");
    assert_eq!(
        scores_over_time(
            &inside,
            &[
                (day, "1201", ("JA8ABC", "Japan", "80M", "CW", "106"), Ok(1)),
                (day, "1202", ("JA7ABC", "Japan", "80M", "CW", "2"), Ok(1)),
                (day, "1203", ("JH7ABC", "Japan", "80M", "CW", "02"), Ok(1)),
                (day, "1204", ("JA1ABC", "Japan", "80M", "CW", "1119"), Ok(1)),
            ]
        ),
        (4, 3, 12)
    );
}

#[test]
fn kanham_pays_five_for_the_young_and_the_unlicensed() {
    let day = "20260429";
    let entry = Entry::new("KANHAM Contest", "Japan", "25");
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (day, "0001", ("JA1ABC", "Japan", "20M", "CW", "10"), Ok(1)),
                (day, "0002", ("JA1ABC", "Japan", "20M", "SSB", "10"), Ok(1)),
                (
                    day,
                    "0003",
                    ("JA1ABC", "Japan", "20M", "AM", "10"),
                    Err("dupe")
                ),
                (day, "0004", ("JH1ABC", "Japan", "20M", "CW", "10Y"), Ok(5)),
                (
                    day,
                    "0005",
                    ("JR8ABC", "Japan", "20M", "SSB", "106N"),
                    Ok(5)
                ),
                (day, "0006", ("K1ABC", "US", "20M", "CW", ""), Ok(1)),
                (day, "0007", ("K2ABC", "US", "20M", "CW", "Y"), Ok(5)),
                (
                    day,
                    "0008",
                    ("JA1ABC", "Japan", "15M", "CW", "10"),
                    Err("hours")
                ),
                (day, "0101", ("JA1ABC", "Japan", "15M", "CW", "10"), Ok(1)),
            ]
        ),
        (19, 3, 57)
    );
}

#[test]
fn croatian_cups_start_again_every_half_hour() {
    let day = "20260110";
    let winter = Entry::new("Zimski KV kup, 9A5K memorijal", "Croatia", "001 ZG");
    assert_eq!(
        scores_over_time(
            &winter,
            &[
                (
                    day,
                    "1301",
                    ("9A1ABC", "Croatia", "80M", "CW", "1 SD"),
                    Ok(3)
                ),
                (
                    day,
                    "1302",
                    ("9A2ABC", "Croatia", "80M", "CW", "4 ZG"),
                    Ok(3)
                ),
                (
                    day,
                    "1303",
                    ("9A1ABC", "Croatia", "80M", "CW", "5 SD"),
                    Err("dupe")
                ),
                (
                    day,
                    "1304",
                    ("9A3ABC", "Croatia", "80M", "SSB", "5 SD"),
                    Err("mode")
                ),
                (
                    day,
                    "1331",
                    ("9A1ABC", "Croatia", "80M", "SSB", "30 SD"),
                    Ok(2)
                ),
                (
                    day,
                    "1401",
                    ("9A1ABC", "Croatia", "80M", "CW", "44 SD"),
                    Ok(3)
                ),
                (
                    day,
                    "1402",
                    ("S51ABC", "Slovenia", "80M", "CW", "2 SD"),
                    Err("Croatian")
                ),
            ]
        ),
        (11, 3, 33)
    );

    let cup = Entry::new("Hrvatski radioamaterski kup", "Croatia", "001 ZG");
    let day = "20260425";
    assert_eq!(
        scores_over_time(
            &cup,
            &[
                (
                    day,
                    "1501",
                    ("9A1ABC", "Croatia", "80M", "CW", "1 ZU"),
                    Ok(3)
                ),
                (
                    day,
                    "1531",
                    ("9A1ABC", "Croatia", "80M", "SSB", "8 ZU"),
                    Ok(2)
                ),
            ]
        ),
        (5, 2, 10)
    );

    // Only stations on the Adriatic send a port.
    let day = "20260920";
    let contacts = [
        (
            day,
            "1501",
            ("9A1ABC", "Croatia", "80M", "CW", "1 RK"),
            Ok(3),
        ),
        (day, "1502", ("9A2ABC", "Croatia", "80M", "CW", "7"), Ok(3)),
        (
            day,
            "1531",
            ("9A1ABC", "Croatia", "80M", "SSB", "9 RK"),
            Ok(2),
        ),
    ];
    let inland = Entry::new("Kup Jadrana", "Croatia", "001");
    assert_eq!(scores_over_time(&inland, &contacts), (8, 2, 16));
    let coast = Entry::new("Kup Jadrana", "Croatia", "001 RK");
    assert_eq!(scores_over_time(&coast, &contacts), (8, 0, 0));
}

#[test]
fn holice_cup_counts_each_district_once() {
    let entry = Entry::new("Holický pohár", "Czechia", "EPA");
    assert_eq!(
        entry.scores(&[
            (("OK1ABC", "Czechia", "80M", "CW", "DDO"), Ok(1)),
            (("OK1ABC", "Czechia", "80M", "SSB", "DDO"), Ok(1)),
            (("OK1ABC", "Czechia", "80M", "SSB", "DDO"), Err("dupe")),
            (("OM3ABC", "Slovakia", "80M", "CW", "LVC"), Ok(1)),
            (("SP5ABC", "Poland", "80M", "CW", "DDO"), Err("Czech")),
        ]),
        (3, 2, 6)
    );
}

#[test]
fn quebec_qso_party_counts_regions_on_each_band() {
    let inside = Entry::new("Quebec QSO Party", "Canada", "MTL");
    assert_eq!(
        inside.scores(&[
            (("VE2ABC", "Canada", "40M", "SSB", "OTS"), Ok(1)),
            (("VE2ABC", "Canada", "40M", "CW", "OTS"), Ok(2)),
            // A mobile in its next region.
            (("VE2ABC", "Canada", "40M", "CW", "LVL"), Ok(2)),
            (("VO1ABC", "Canada", "40M", "SSB", "NL"), Ok(1)),
            (("VO1BC", "Canada", "40M", "SSB", "NF"), Ok(1)),
            (("K1ABC", "US", "40M", "SSB", "NY"), Ok(1)),
            (("F5ABC", "France", "40M", "SSB", "DX"), Ok(1)),
            (("G4ABC", "England", "40M", "SSB", "DX"), Ok(1)),
            (("K1ABC", "US", "20M", "SSB", "NY"), Ok(1)),
        ]),
        (11, 6, 66)
    );
    let outside = Entry::new("Quebec QSO Party", "US", "NY");
    assert_eq!(
        outside.scores(&[
            (("VE2ABC", "Canada", "40M", "SSB", "OTS"), Ok(1)),
            (("VE3ABC", "Canada", "40M", "SSB", "ON"), Err("Quebec")),
        ]),
        (1, 1, 1)
    );
}

#[test]
fn danish_holiday_contests_count_prefixes_in_each_period() {
    let day = "20261226";
    let jul = Entry::new("EDR Juletest, SSB", "Denmark", "001");
    assert_eq!(
        scores_over_time(
            &jul,
            &[
                (day, "0731", ("OZ7ABC", "Denmark", "80M", "SSB", "3"), Ok(2)),
                (day, "0732", ("5Q7ABC", "Denmark", "80M", "SSB", "1"), Ok(2)),
                (day, "0733", ("OZ7BC", "Denmark", "80M", "SSB", "5"), Ok(2)),
                (
                    day,
                    "0734",
                    ("OZ7ABC", "Denmark", "80M", "SSB", "4"),
                    Err("dupe")
                ),
                (
                    day,
                    "0735",
                    ("SM7ABC", "Sweden", "80M", "SSB", "4"),
                    Err("Faroes")
                ),
                (
                    day,
                    "0931",
                    ("OZ1ABC", "Denmark", "80M", "SSB", "4"),
                    Err("hours")
                ),
                (
                    day,
                    "1416",
                    ("OZ7ABC", "Denmark", "80M", "SSB", "30"),
                    Ok(2)
                ),
            ]
        ),
        (8, 3, 24)
    );
    let day = "20261227";
    let new_year = Entry::new("EDR Nytårstest, CW", "Denmark", "001");
    assert_eq!(
        scores_over_time(
            &new_year,
            &[
                (day, "1201", ("OZ7ABC", "Denmark", "80M", "CW", "3"), Ok(2)),
                (
                    day,
                    "1202",
                    ("OZ1ABC", "Denmark", "40M", "CW", "3"),
                    Err("half hour")
                ),
                (day, "1231", ("OZ7ABC", "Denmark", "40M", "CW", "9"), Ok(2)),
            ]
        ),
        (4, 2, 8)
    );
}

#[test]
fn zavod_cav_adds_points_for_members() {
    let entry = Entry::new("Závod ČAV", "Czechia", "001");
    assert_eq!(
        entry
            .scores(&[
                (("OK5CAV", "Czechia", "80M", "CW", "CAVABC"), Ok(5)),
                (("OK1ABC", "Czechia", "80M", "CW", "CAV021"), Ok(2)),
                (("OM3ABC", "Slovakia", "80M", "CW", "023"), Ok(1)),
                (("OM3ABC", "Slovakia", "80M", "CW", "024"), Err("dupe")),
            ])
            .2,
        8
    );
}

#[test]
fn ta_world_wide_pays_five_for_a_turkish_station() {
    let entry = Entry::new("TA World Wide DX Contest, CW", "Germany", "14");
    assert_eq!(
        entry.scores(&[
            (("TA2ABC", "Türkiye", "20M", "CW", "20"), Ok(5)),
            (("F5ABC", "France", "20M", "CW", "14"), Ok(2)),
            (("DL2ABC", "Germany", "20M", "CW", "14"), Ok(1)),
            (("JA1ABC", "Japan", "20M", "CW", "25"), Ok(3)),
        ]),
        (11, 7, 77)
    );
    let turkey = Entry::new("TA World Wide DX Contest, RTTY", "Türkiye", "20");
    assert_eq!(
        turkey.scores(&[
            (("TA2ABC", "Türkiye", "20M", "RTTY", "20"), Ok(1)),
            (("DL1ABC", "Germany", "20M", "RTTY", "14"), Ok(3)),
            (("JA1ABC", "Japan", "20M", "RTTY", "25"), Ok(2)),
        ]),
        (6, 6, 36)
    );
}

#[test]
fn mexico_rtty_counts_states_and_countries_on_each_band() {
    let entry = Entry::new("Mexico RTTY International Contest", "US", "001");
    assert_eq!(
        entry.scores(&[
            (("XE1ABC", "Mexico", "20M", "RTTY", "CDMX"), Ok(4)),
            (("XE2ABC", "Mexico", "20M", "RTTY", "NL"), Ok(4)),
            (("K1ABC", "US", "20M", "RTTY", "12"), Ok(2)),
            (("F5ABC", "France", "20M", "RTTY", "7"), Ok(3)),
            (("XE1ABC", "Mexico", "40M", "RTTY", "CDMX"), Ok(4)),
        ]),
        (17, 7, 119)
    );
}

#[test]
fn parla_leaves_out_the_own_province_and_district() {
    let mut entry = Entry::new("Concurso Parla CW", "Spain", "M");
    entry.call = "EA4ABC";
    let day = "20261114";
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (day, "2001", ("EA4BC", "Spain", "80M", "CW", "M"), Ok(1)),
                (day, "2002", ("EA4URP", "Spain", "80M", "CW", "PA"), Ok(5)),
                (day, "2003", ("EA7ABC", "Spain", "80M", "CW", "PA"), Ok(3)),
                (day, "2004", ("EA1ABC", "Spain", "80M", "CW", "LU"), Ok(1)),
                (
                    day,
                    "2005",
                    ("CT1ABC", "Portugal", "80M", "CW", "CT"),
                    Ok(1)
                ),
                (
                    day,
                    "2006",
                    ("F5ABC", "France", "80M", "CW", "M"),
                    Err("Portugal")
                ),
                (
                    "20261115",
                    "0731",
                    ("EA1ABC", "Spain", "40M", "CW", "LU"),
                    Ok(1)
                ),
            ]
        ),
        // PA, CT and Lugo with districts 7 and 1, then Lugo with district 1.
        (12, 7, 84)
    );
}

#[test]
fn ea_qrp_pays_by_the_kind_of_station_and_counts_spain_once() {
    let entry = Entry::new("EA-QRP CW Contest", "Spain", "B");
    let day = "20260418";
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (day, "1901", ("EA1ABC", "Spain", "20M", "CW", "B M"), Ok(1)),
                (
                    day,
                    "1902",
                    ("EA8ABC", "Canary Islands", "20M", "CW", "BM"),
                    Ok(1)
                ),
                (day, "1903", ("F5ABC", "France", "20M", "CW", "C"), Ok(10)),
                (day, "1904", ("F6ABC", "France", "20M", "CW", "B"), Ok(2)),
                (day, "1905", ("K1ABC", "US", "20M", "CW", "A"), Ok(5)),
                (day, "1906", ("K2ABC", "US", "20M", "CW", "B"), Ok(4)),
                (day, "1907", ("K2ABC", "US", "15M", "CW", "B"), Err("hours")),
            ]
        ),
        // Two members, Spain, France and the United States.
        (23, 5, 115)
    );
}

#[test]
fn latvian_activity_adds_500_for_each_square() {
    let entry = Entry::new(
        "Latvian VHF Activity Contest (YLAC), 144 MHz",
        "Latvia",
        "KO26AA",
    );
    let seen = entry.scores(&[
        (("YL2ABC", "Latvia", "2M", "SSB", "KO26AA"), Ok(0)),
        (("YL2ABC", "Latvia", "2M", "FM", "KO26AA"), Err("dupe")),
    ]);
    assert_eq!(seen.2, 500);
}

#[test]
fn arrl_10_ghz_counts_a_station_again_after_a_move_of_16_km() {
    let entry = Entry::new("ARRL 10 GHz and Up Contest", "US", "FN31PR");
    let mut session = entry.session();
    let mut log = |day: &str, time: &str, sent: &str, contact: Contact| {
        let mut qso = entry.qso(contact);
        qso.stx = Some(sent.into());
        qso.qso_date = UtcDate::parse_adif(day).unwrap();
        qso.time_on = UtcTime::parse_adif(time).unwrap();
        let seen = session.log(qso);
        let told = if seen.dupe {
            Err("dupe".to_string())
        } else {
            seen.not_counted.map_or(Ok(seen.points), Err)
        };
        (told, session.score().total)
    };
    let km = |a: &str, b: &str| {
        let [a, b] = [a, b].map(|g| Grid::parse(g).unwrap());
        a.km_to(&b) as u32
    };
    let far = km("FN31PR", "FN42AA");
    let (first, second) = ("20270821", "20270919");
    let at = |call, grid| (call, "US", "3CM", "SSB", grid);
    assert_eq!(
        log(first, "0900", "FN31PR", at("K1ABC", "FN42AA")),
        (Ok(far), i64::from(far) + 100)
    );
    // The next locator is some 7 km away, and the one after that 28 km.
    let dupe = || Err("dupe".to_string());
    assert_eq!(
        log(first, "0910", "FN31PR", at("K1ABC", "FN42BA")).0,
        dupe()
    );
    assert_eq!(
        log(second, "0900", "FN31QR", at("K1ABC/P", "FN42AA")).0,
        dupe()
    );
    let (moved, total) = log(second, "0905", "FN31PR", at("K1ABC/P", "FN42EA"));
    let further = km("FN31PR", "FN42EA");
    assert_eq!(moved, Ok(further));
    // The call brings its 100 points only once on the band.
    assert_eq!(total, i64::from(far + further) + 100);
    // The entrant moves instead.
    let own = log(second, "0910", "FN32PR", at("K1ABC", "FN42AA"));
    assert_eq!(own.0, Ok(km("FN32PR", "FN42AA")));
    // 24 GHz pays twice the distance.
    let k = log(
        second,
        "0915",
        "FN31PR",
        ("K1ABC", "US", "1.25CM", "CW", "FN42AA"),
    );
    assert_eq!(k.0, Ok(2 * far));
    let late = log("20270920", "0800", "FN31PR", at("K2ABC", "FN42AA"));
    assert!(late.0.unwrap_err().contains("0759"));
}

#[test]
fn amsat_field_day_counts_one_fm_contact_for_each_satellite() {
    let entry = Entry::new("AMSAT Field Day", "US", "1A CT");
    let mut session = entry.session();
    let mut log = |satellite: &str, call: &'static str, mode: &'static str| {
        let mut qso = entry.qso((call, "US", "2M", mode, "2A EMA"));
        if !satellite.is_empty() {
            qso.set_adif_value("PROP_MODE", Some("SAT"));
            qso.set_adif_value("SAT_NAME", Some(satellite));
        }
        let seen = session.log(qso);
        (seen.points, seen.dupe, seen.not_counted.is_some())
    };
    assert_eq!(log("SO-50", "K1ABC", "FM"), (1, false, false));
    assert_eq!(log("SO-50", "K2ABC", "FM"), (0, true, false));
    assert_eq!(log("ISS", "K2ABC", "FM"), (1, false, false));
    assert_eq!(log("AO-7", "K1ABC", "SSB"), (1, false, false));
    assert_eq!(log("AO-7", "K1ABC", "CW"), (3, false, false));
    assert_eq!(log("RS-44", "K1ABC", "SSB"), (1, false, false));
    assert_eq!(log("AO-7", "K1ABC", "SSB"), (0, true, false));
    assert_eq!(log("AO-7", "K2ABC", "SSB"), (1, false, false));
    assert_eq!(log("", "K3ABC", "SSB"), (0, false, true));
    assert_eq!(session.score().total, 8);
}

#[test]
fn saratov_championship_counts_stations_and_districts_on_each_band() {
    let entry = Entry::new("Saratov Oblast Championship (R4C)", "Russia", "001");
    let day = "20261120";
    assert_eq!(
        scores_over_time(
            &entry,
            &[
                (
                    day,
                    "1401",
                    ("R4CAA", "Russia", "80M", "CW", "3 SA06"),
                    Ok(1)
                ),
                (
                    day,
                    "1402",
                    ("R4CAA", "Russia", "80M", "CW", "4 SA06"),
                    Err("dupe")
                ),
                (
                    day,
                    "1403",
                    ("R4CAA", "Russia", "80M", "SSB", "5 SA06"),
                    Ok(1)
                ),
                (
                    day,
                    "1501",
                    ("R4CAA", "Russia", "80M", "CW", "30 SA06"),
                    Ok(1)
                ),
                (
                    day,
                    "1502",
                    ("R4CAB", "Russia", "80M", "CW", "31 SA06"),
                    Ok(1)
                ),
                (day, "1503", ("UA3ABC", "Russia", "40M", "CW", "7"), Ok(1)),
            ]
        ),
        // Two stations and a district on 80 m, and a station on 40 m.
        (5, 4, 20)
    );
}

#[test]
fn ukrainian_and_serbian_contests_pay_for_the_host() {
    for (name, host, call, other, place, near, far) in [
        (
            "Ukrainian DX Contest",
            "Ukraine",
            "UR5ABC",
            "UR5ABD",
            "KI",
            2,
            3,
        ),
        ("YU DX Contest", "Serbia", "YU1ABC", "YU1ABD", "BGD", 2, 4),
    ] {
        let abroad = Entry::new(name, "France", "1").signing("F5ABC");
        assert_eq!(
            abroad.scores(&[
                ((call, host, "20M", "CW", place), Ok(10)),
                ((call, host, "20M", "SSB", place), Ok(10)),
                (("F5ABD", "France", "20M", "CW", "4"), Ok(1)),
                (("DL1ABC", "Germany", "20M", "CW", "5"), Ok(near)),
                (("K1ABC", "US", "20M", "CW", "6"), Ok(far)),
                (("K1ABC", "US", "20M", "CW", "7"), Err("dupe")),
            ]),
            // Four countries and the host's oblast or county.
            (
                u64::from(21 + near + far),
                5,
                i64::from(21 + near + far) * 5
            ),
            "{name}"
        );
        let home = Entry::new(name, host, place).signing(call);
        assert_eq!(
            home.scores(&[
                ((other, host, "20M", "CW", place), Ok(1)),
                (("F5ABC", "France", "20M", "CW", "5"), Ok(near)),
            ]),
            (u64::from(1 + near), 2, i64::from(1 + near) * 2),
            "{name}"
        );
    }
}

#[test]
fn inorc_counts_each_naval_station_once() {
    let entry = Entry::new("INORC Contest", "US", "1").signing("K1ABC");
    assert_eq!(
        entry.scores(&[
            (("I1ABC", "Italy", "20M", "CW", "IN661"), Ok(10)),
            (("I1ABC", "Italy", "40M", "CW", "IN661"), Ok(10)),
            (("I1ABC", "Italy", "40M", "CW", "IN661"), Err("dupe")),
            (("F5ABC", "France", "20M", "CW", "12"), Ok(1)),
        ]),
        (21, 1, 21)
    );
}

#[test]
fn omiss_counts_members_twice_and_each_place_once() {
    let mut entry = Entry::new("OMISS QSO Party", "US", "CT");
    entry.power = Some("Low, over 10 through 100 watts");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "20M", "SSB", "DC 1234"), Ok(2)),
            (("K1ABC", "US", "20M", "SSB", "DC 1234"), Err("dupe")),
            (("K1ABC", "US", "40M", "SSB", "DC 1234"), Ok(2)),
            (("VE1AMXT", "Canada", "40M", "SSB", "NS"), Ok(1)),
            (("G1AMXT", "England", "40M", "SSB", "DX"), Ok(1)),
            (("F1AMXT", "France", "20M", "SSB", "DX 456"), Ok(2)),
            (("W1AMXY", "US", "17M", "SSB", "CT"), Err("band")),
            (("W1AMXY", "US", "20M", "FM", "CT"), Err("FM")),
        ]),
        (8, 3, 48)
    );

    for exchange in ["ZZ", "CT BAD"] {
        let qso = entry.qso(("W1AMXY", "US", "20M", "SSB", exchange));
        assert!(entry.session().check(&qso).exchange.is_some());
    }

    let claims = Claims {
        power: Some("QRP, up to 10 watts".into()),
        bonuses: [(entry.contest.bonuses[0].name.clone(), 1)].into(),
        ..Claims::default()
    };
    let rules = entry.contest.rules_claiming(EntryClass::default(), &claims);
    let mut session = ContestSession::new(rules);
    session.log(entry.qso(("K1AMXT", "US", "20M", "SSB", "CT 123")));
    session.log(entry.qso(("W1AMXY", "US", "20M", "SSB", "MA")));
    assert_eq!(session.score().total, 3 * 3 * 2 + 500);
}

#[test]
fn foc_parties_count_contacts_on_each_band() {
    let windle = Entry::new("FOC Bill Windle QSO Party", "US", "PAT");
    assert_eq!(
        windle.scores(&[
            (("K1ABC", "US", "20M", "CW", "SAM 1234"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "SAM 1234"), Err("dupe")),
            (("W1AMXY", "US", "40M", "CW", "KIM"), Ok(1)),
            (("K1ABC", "US", "30M", "CW", "SAM 1234"), Err("band")),
        ]),
        (2, 0, 2)
    );
    let bad_number = windle.qso(("K1AMXT", "US", "20M", "CW", "PAT BAD"));
    assert!(windle.session().check(&bad_number).exchange.is_some());

    let memorial = Entry::new("FOC Memorial Day QSO Party", "US", "CT PAT K1AMXT");
    assert_eq!(
        memorial.scores(&[
            (("K1ABC", "US", "6M", "CW", "CT SAM W1AMXY"), Ok(1)),
            (("K1ABC", "US", "6M", "CW", "CT SAM W1AMXY"), Err("dupe")),
            (("K1ABC", "US", "20M", "CW", "CT SAM W1AMXY"), Ok(1)),
        ]),
        (2, 0, 2)
    );
    for exchange in ["CT SAM", "CT SAM BAD"] {
        let qso = memorial.qso(("K1ABC", "US", "40M", "CW", exchange));
        assert!(memorial.session().check(&qso).exchange.is_some());
    }
}

#[test]
fn ok_dx_rtty_counts_czech_stations_for_foreign_entrants() {
    let away = Entry::new("OK DX RTTY Contest", "US", "5");
    assert_eq!(
        away.scores(&[
            (("OK1AMXT", "Czechia", "20M", "RTTY", "15"), Ok(2)),
            (("OK1AMXY", "Czechia", "20M", "RTTY", "15"), Ok(2)),
            (("OK1AMXT", "Czechia", "40M", "RTTY", "15"), Ok(6)),
            (("K1ABC", "US", "40M", "RTTY", "4"), Ok(3)),
            (("K1ABC", "US", "20M", "RTTY", "4"), Ok(1)),
            (("K1ABC", "US", "20M", "RTTY", "4"), Err("dupe")),
            (("K1AMXT", "US", "20M", "FT8", "4"), Err("FT8")),
        ]),
        (14, 7, 98)
    );
    let home = Entry::new("OK DX RTTY Contest", "Czechia", "15");
    assert_eq!(
        home.scores(&[(("OK1AMXT", "Czechia", "80M", "RTTY", "15"), Ok(3))]),
        (3, 1, 3)
    );
    let bad = home.qso(("K1AMXT", "US", "20M", "RTTY", "41"));
    assert!(home.session().check(&bad).exchange.is_some());
}

#[test]
fn practical_wireless_counts_squares_and_rejects_repeat_modes() {
    for (name, band) in [
        ("Practical Wireless 144 MHz Contest", "2M"),
        ("Practical Wireless 70 MHz Contest", "4M"),
    ] {
        let e = Entry::new(name, "England", "001 FN31AA");
        assert_eq!(
            e.scores(&[
                (("K1ABC", "US", band, "FM", "001 FN31AA"), Ok(1)),
                (("K1ABC", "US", band, "CW", "002 FN31AA"), Err("dupe")),
                (("K1AMXT", "US", band, "AM", "003 FN31AB"), Ok(1)),
                (("W1AMXY", "US", band, "SSB", "004 FN32AA"), Ok(1)),
                (("N0CALL", "US", band, "FT8", "005 FN31AA"), Err("FT8")),
            ]),
            (3, 2, 6)
        );
    }
}

#[test]
fn rttyops_weekend_scores_distance_plus_a_bonus_for_each_square() {
    let e = Entry::new("RTTYops Weekend Sprint", "US", "001 PAT FN31AA");
    assert_eq!(
        e.scores(&[
            (("K1ABC", "US", "20M", "RTTY", "001 SAM FN31AA"), Ok(1)),
            (
                ("K1ABC", "US", "20M", "RTTY", "002 SAM FN31AA"),
                Err("dupe")
            ),
            (("K1ABC", "US", "40M", "RTTY", "003 SAM FN31AA"), Ok(1)),
        ]),
        (2, 0, 502)
    );
}

#[test]
fn agb_and_rcwc_allow_repeats_in_the_next_round() {
    for name in [
        "AGB Nemiga Contest",
        "AGB Party",
        "AGB New Year Snowball Contest",
        "Russian CW Club Mini-Test",
    ] {
        let rcwc = name == "Russian CW Club Mini-Test";
        let e = Entry::new(name, "US", "001").at("1600");
        let member = if rcwc { "CM123" } else { "001/123" };
        let mut s = e.session();
        let mut q = e.qso(("K1ABC", "US", "80M", "CW", member));
        assert_eq!(s.log(q.clone()).points, if rcwc { 1 } else { 5 });
        q.time_on = UtcTime::parse_adif("1614").unwrap();
        assert!(s.check(&q).dupe);
        q.time_on = UtcTime::parse_adif("1615").unwrap();
        assert_eq!(s.check(&q).dupe, rcwc);
        q.time_on = UtcTime::parse_adif("1630").unwrap();
        assert!(!s.log(q).dupe);
        assert_eq!(
            s.log(e.qso(("G1AMXT", "England", "80M", "CW", "002")))
                .points,
            if rcwc { 1 } else { 3 }
        );
        assert_eq!(s.score().total, if rcwc { 3 } else { 39 });
    }
    let e = Entry::new("AGB Party", "US", "");
    assert_eq!(
        e.scores(&[
            (("G1AMXT", "England", "40M", "FT8", ""), Ok(1)),
            (("G1AMXT", "England", "40M", "FT4", ""), Ok(1)),
        ]),
        (2, 1, 2)
    );
}

#[test]
fn kansas_and_arkansas_use_distinct_home_multipliers_and_bonuses() {
    let k = Entry::new("Kansas QSO Party", "US", "ALL");
    assert_eq!(
        k.scores(&[
            (("K1ABC", "US", "20M", "CW", "ALL"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "AND"), Ok(3)),
            (("W1AMXY", "US", "40M", "SSB", "CT"), Ok(2)),
            (("K1AMXT", "US", "40M", "RTTY", "DX"), Ok(3)),
        ]),
        (11, 3, 33)
    );
    let mut a = Entry::new("Arkansas QSO Party", "US", "ARK");
    a.power = Some("Mobile, portable or rover");
    a.contest.bonus_stations[0].calls = vec!["K1ABC".into()];
    assert_eq!(
        a.scores(&[
            (("K1ABC", "US", "20M", "CW", "ARK"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "ARK"), Err("dupe")),
            (("K1ABC", "US", "20M", "CW", "BEN"), Ok(2)),
            (("W1AMXY", "US", "40M", "SSB", "CT"), Ok(2)),
        ]),
        (6, 3, 418)
    );
    let ft = Entry::new("Kansas QSO Party, FT4 and FT8", "US", "FN31");
    assert_eq!(
        ft.scores(&[
            (("K1ABC", "US", "20M", "FT8", "FN31"), Ok(1)),
            (("K1ABC", "US", "20M", "FT4", "FN31"), Ok(1)),
            (("K1ABC", "US", "20M", "FT8", "FN31"), Err("dupe")),
        ]),
        (2, 0, 2)
    );
}

#[test]
fn jlrs_distinguishes_party_members_and_hina_contacts() {
    let hina = Entry::new("JLRS Hina 33 Contest", "Japan", "");
    assert_eq!(
        hina.scores(&[
            (("K1ABC", "US", "20M", "CW", "YL"), Ok(10)),
            (("K1ABC", "US", "20M", "SSB", "YL"), Err("dupe")),
            (("K1AMXT", "US", "20M", "CW", ""), Ok(1)),
        ]),
        (11, 0, 11)
    );
    let om = Entry::new("JLRS Party Contest", "US", "");
    assert_eq!(
        om.scores(&[
            (("JA1AMXT", "Japan", "20M", "CW", "M"), Ok(5)),
            (("JA1AMXY", "Japan", "20M", "CW", "Y"), Ok(1)),
            (("K1ABC", "US", "20M", "SSB", ""), Err("YL")),
        ]),
        (6, 0, 6)
    );
    let yl = Entry::new("JLRS Party Contest", "Japan", "M");
    assert_eq!(
        yl.scores(&[
            (("JA1AMXT", "Japan", "20M", "SSB", "Y"), Ok(5)),
            (("K1ABC", "US", "20M", "CW", ""), Ok(1)),
        ]),
        (6, 0, 6)
    );
}

#[test]
fn florida_parks_distinguish_digital_modes_and_close_overnight() {
    let e = Entry::new("Florida State Parks on the Air", "US", "");
    assert_eq!(
        e.scores(&[
            (("K1ABC", "US", "20M", "CW", "CT"), Ok(2)),
            (("K1ABC", "US", "20M", "FT8", "FN31"), Ok(1)),
            (("K1ABC", "US", "20M", "FT4", "FN31"), Ok(1)),
            (("K1ABC", "US", "20M", "FT4", "FN31"), Err("dupe")),
            (("K1AMXT", "US", "20M", "SSB", ""), Ok(1)),
        ]),
        (5, 0, 5)
    );
    let mut q = e.qso(("K1ABC", "US", "20M", "CW", "CT"));
    q.time_on = UtcTime::parse_adif("1159").unwrap();
    assert!(e.session().check(&q).not_counted.is_some());
}

#[test]
fn firac_hf_counts_member_countries_and_vhf_counts_members() {
    for mode in ["CW", "SSB"] {
        let e = Entry::new(&format!("FIRAC HF Contest, {mode}"), "US", "001");
        assert_eq!(
            e.scores(&[
                (("K1ABC", "US", "20M", mode, "001 F"), Ok(10)),
                (("K1ABC", "US", "40M", mode, "002 F"), Ok(10)),
                (("G1AMXT", "England", "40M", mode, "003"), Ok(1)),
                (("F1AMXT", "France", "20M", mode, "004 F"), Ok(10)),
            ]),
            (31, 2, 62)
        );
    }
    let vhf = Entry::new("FIRAC VHF Contest", "US", "001 FN31AA");
    assert_eq!(
        vhf.scores(&[
            (("K1ABC", "US", "2M", "SSB", "001 FN31AA FIRAC"), Ok(1)),
            (("K1AMXT", "US", "2M", "SSB", "002 FN31AA"), Ok(1)),
            (("W1AMXY", "US", "2M", "SSB", "003 FN31AA FIRAC"), Ok(1)),
        ]),
        (3, 2, 6)
    );
}

#[test]
fn bcc_meteor_scatter_scores_the_calling_procedure_and_prefixes() {
    let e = Entry::new("Bavarian Contest Club Meteor Scatter Contest", "US", "");
    assert_eq!(
        e.scores(&[
            (("K1ABC", "US", "2M", "CW", "L"), Ok(6)),
            (("K1AMXT", "US", "2M", "CW", ""), Ok(2)),
            (("W1AMXY", "US", "2M", "MSK144", "L"), Ok(3)),
            (("G1AMXT", "England", "2M", "FSK441", ""), Ok(1)),
            (("W1AMXY", "US", "2M", "MSK144", ""), Err("dupe")),
        ]),
        (12, 3, 36)
    );
}

#[test]
fn am_rally_counts_places_only_once_across_bands() {
    let e = Entry::new("AM Rally", "US", "PAT QTH CT");
    assert_eq!(
        e.scores(&[
            (("K1ABC", "US", "20M", "AM", "SAM QTH CT"), Ok(1)),
            (("K1ABC", "US", "20M", "AM", "SAM QTH CT"), Err("dupe")),
            (("K1ABC", "US", "40M", "AM", "SAM QTH CT"), Ok(1)),
            (("G1AMXT", "England", "40M", "AM", "PAT QTH GB"), Ok(1)),
            (("W1AMXY", "US", "40M", "SSB", "KIM QTH MA"), Err("SSB")),
        ]),
        (3, 0, 5)
    );
}

#[test]
fn straight_key_events_are_unscored_and_record_the_guest_operator() {
    let e = Entry::new("SKCC K3Y Anniversary Event", "US", "CT PAT");
    assert_eq!(
        e.scores(&[
            (("K1ABC", "US", "20M", "CW", "CT SAM K1AMXT 123T"), Ok(0)),
            (
                ("K1ABC", "US", "20M", "CW", "CT SAM K1AMXT 123T"),
                Err("dupe")
            ),
            (("K1ABC", "US", "20M", "CW", "CT KIM W1AMXY 456"), Ok(0)),
        ]),
        (0, 0, 0)
    );
    let f = Entry::new("FISTS G3ZQS Memorial Straight Key Event", "US", "");
    assert_eq!(
        f.scores(&[
            (("K1ABC", "US", "40M", "CW", ""), Ok(0)),
            (("K1AMXT", "US", "20M", "SSB", ""), Err("SSB")),
        ]),
        (0, 0, 0)
    );
}

#[test]
fn wrtc_separates_hq_and_dxcc_and_excludes_mobile_multipliers() {
    let e = Entry::new("World Radiosport Team Championship", "England", "27");
    assert_eq!(
        e.scores(&[
            (("K1ABC", "US", "20M", "CW", "ARRL"), Ok(5)),
            (("K1ABC", "US", "20M", "SSB", "ARRL"), Ok(5)),
            (("K1AMXT", "US", "20M", "SSB", "8"), Ok(5)),
            (("W1AMXY", "US", "20M", "CW", "R2"), Ok(5)),
            (("G1AMXT", "England", "20M", "CW", "27"), Ok(2)),
            (("JA1AMXT/AM", "Japan", "20M", "CW", "45"), Ok(2)),
            (("N0CALL/MM", "sea", "20M", "SSB", "32"), Ok(2)),
        ]),
        (26, 4, 104)
    );
}

#[test]
fn rcwc_rpx_counts_each_russian_prefix_once() {
    let e = Entry::new("Russian CW Club RPX Contest", "US", "001");
    assert_eq!(
        e.scores(&[
            (("R1AMXT", "Russia", "20M", "CW", "001"), Ok(10)),
            (("R1AMXT", "Russia", "40M", "CW", "002"), Ok(10)),
            (("RA1AMXY", "Russia", "20M", "CW", "003"), Ok(10)),
            (("K1ABC", "US", "20M", "CW", "004"), Ok(5)),
        ]),
        (35, 2, 70)
    );
}

#[test]
fn volta_counts_areas_but_only_one_four_band_bonus_per_dx_country() {
    let e = Entry::new("Alessandro Volta RTTY Contest", "France", "001 14");
    assert_eq!(e.contest.cabrillo_name(), "A. VOLTA RTTY");
    assert_eq!(
        e.scores(&[
            (("K1ABC", "US", "80M", "RTTY", "001 05"), Ok(36)),
            (("K1ABC", "US", "80M", "RTTY", "002 05"), Err("dupe")),
            (("K1AMXT", "US", "80M", "RTTY", "003 05"), Ok(36)),
            (("K2AMXT", "US", "80M", "RTTY", "004 05"), Ok(36)),
            (("K1ABC", "US", "40M", "RTTY", "005 05"), Ok(18)),
            (("K1ABC", "US", "20M", "RTTY", "006 05"), Ok(18)),
            (("K2AMXT", "US", "15M", "RTTY", "007 05"), Ok(18)),
            (("K2AMXT", "US", "10M", "RTTY", "008 05"), Ok(36)),
            (
                ("F1AMXT", "France", "10M", "RTTY", "009 14"),
                Err("does not count")
            ),
        ]),
        (198, 7, 198 * 7 * 7)
    );
    let us = Entry::new("Alessandro Volta RTTY Contest", "US", "001 05").signing("K1ABC");
    assert_eq!(
        us.scores(&[
            (
                ("K1AMXT", "US", "80M", "RTTY", "001 05"),
                Err("does not count")
            ),
            (("K2AMXT", "US", "80M", "RTTY", "002 05"), Ok(2)),
        ]),
        (2, 1, 2)
    );
    let mut invalid = e.contest;
    invalid.zone_points[0].pop();
    assert!(invalid.check().is_err());
}

#[test]
fn zombie_shuffle_combines_high_bands_and_counts_rebirths() {
    let e = Entry::new("Zombie Shuffle", "US", "KS 1027 ELVIRA");
    let day = "20261030";
    let bonus = ("K1ABC", "US", "20M", "CW", "AR 4321 IGOR");
    assert_eq!(
        scores_over_time(
            &e,
            &[
                (day, "1900", bonus, Ok(4321)),
                (day, "2059", bonus, Err("dupe")),
                (day, "2100", bonus, Ok(4321)),
                (
                    day,
                    "2101",
                    ("N0CALL", "US", "15M", "CW", "KS 123 BOO"),
                    Ok(123)
                ),
                (
                    day,
                    "2102",
                    ("N0CALL", "US", "10M", "CW", "KS 123 BOO"),
                    Ok(123)
                ),
            ]
        ),
        (8888, 6, 8642 * 4 + 246 * 2 + 666)
    );
    let bad = e.qso(("K1AMXT", "US", "40M", "CW", "KS BOO"));
    assert!(e.session().check(&bad).exchange.is_some());
}

#[test]
fn sasquatch_stomp_counts_below_zero() {
    let e = Entry::new("Sasquatch Stomp", "US", "WA 999 WAYNE");
    // The sponsor's own example, with other calls.
    let mut session = e.session();
    for (call, report, received, points) in [
        ("K1AMXR", "599", "WA 814 YETI", 814 + 999),
        ("K1AMXT", "559", "GA 936 JIM", 936),
        ("N0CALL", "599", "WA 363 LEN", 363),
        // Outside the Stomp, so the report counts.
        ("W1AMXT", "559", "MD JAMES", 559),
    ] {
        let mut qso = e.qso((call, "US", "20M", "CW", received));
        qso.rst_rcvd = Some(report.into());
        let seen = session.log(qso);
        assert_eq!(
            (seen.points, seen.exchange, seen.dupe),
            (points, None, false)
        );
    }
    let score = session.score();
    assert_eq!((score.points, score.factor), (2672 + 999, 4));
    assert_eq!(score.total, -(3671 * 4) - 9999);

    let day = "20270326";
    let again = ("K1AMXR", "US", "40M", "CW", "WA 998 YETINA");
    let worth = Ok(998 + 999);
    assert_eq!(
        scores_over_time(
            &e,
            &[
                (day, "1900", again, worth),
                (day, "1959", again, Err("dupe")),
                (day, "2000", again, worth),
            ]
        ),
        (3994, 0, -(3994 * 2) - 9999)
    );
}

#[test]
fn russian_160_restarts_dupes_but_keeps_regions_between_rounds() {
    let e = Entry::new("Russian 160 Meter Contest", "Russia", "KO85");
    let day = "20261218";
    let cw = ("UA3AMXT", "Russia", "160M", "CW", "KO85");
    assert_eq!(
        scores_over_time(
            &e,
            &[
                (day, "1800", cw, Ok(10)),
                (day, "1829", cw, Err("dupe")),
                (
                    day,
                    "1829",
                    ("UA3AMXT", "Russia", "160M", "SSB", "KO85"),
                    Ok(20)
                ),
                (day, "1830", cw, Ok(10)),
                (
                    day,
                    "1831",
                    ("UA3LAMX", "Russia", "160M", "CW", "KO80"),
                    Ok(11)
                ),
            ]
        ),
        (51, 5, 255)
    );
    let bad = e.qso(("K1AMXT", "US", "160M", "CW", "XX99"));
    assert!(e.session().check(&bad).exchange.is_some());
}

#[test]
fn bcc_party_marks_members_locally_and_counts_sizes_per_mode() {
    let mut e = Entry::new("Bavarian Contest Club QSO Party", "US", "M");
    e.contest.scoring[0].when.calls = vec!["N0CALL".into()];
    assert_eq!(
        e.scores(&[
            (("K1ABC", "US", "80M", "CW", "M MEM"), Ok(2)),
            (("K1ABC", "US", "80M", "CW", "M"), Err("dupe")),
            (("K1AMXT", "US", "80M", "CW", "M"), Ok(1)),
            (("K1ABC", "US", "80M", "SSB", "M MEM"), Ok(2)),
            (("N0CALL", "US", "80M", "RTTY", "XL MEM"), Ok(5)),
            (("W1AMXY", "US", "80M", "CW", "000"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "M"), Err("40m")),
        ]),
        (11, 3, 33)
    );
    let marked = e.qso(("K1ABC", "US", "80M", "CW", "M mem"));
    let plain = e.qso(("K1AMXT", "US", "80M", "CW", "000"));
    let written = e.contest.for_cabrillo(&[marked.clone(), plain]);
    assert_eq!(written[0].srx.as_deref(), Some("M"));
    assert_eq!(written[0].stx.as_deref(), Some("M"));
    assert_eq!(written[1].srx.as_deref(), Some("000"));
    assert_eq!(marked.srx.as_deref(), Some("M mem"));
    let bad = e.qso(("K1ABC", "US", "80M", "CW", "6XL"));
    assert!(e.session().check(&bad).exchange.is_some());
}

#[test]
fn ref_counts_french_departments_and_overseas_on_each_band() {
    let home = Entry::new("REF Contest, CW", "France", "75");
    assert_eq!(
        home.scores(&[
            (("F1AMXT", "France", "80M", "CW", "69"), Ok(6)),
            (("F1AMXT", "France", "80M", "CW", "69"), Err("dupe")),
            (("F1AMXT", "France", "40M", "CW", "69"), Ok(6)),
            (("F6REF", "France", "80M", "CW", "00"), Ok(6)),
            (("TK5AMXT", "Corsica", "80M", "CW", "2A"), Ok(6)),
            (("FM5AMXT", "Martinique", "80M", "CW", "FM"), Ok(15)),
            // The number of a foreign station is no department.
            (("DL1AMXT", "Germany", "80M", "CW", "69"), Ok(1)),
            (("K1ABC", "US", "80M", "CW", "001"), Ok(2)),
            (("K1ABC/MM", "sea", "80M", "CW", "12"), Ok(3)),
            (("F1AMXT", "France", "20M", "CW", "20"), Ok(6)),
            (("F1AMXT", "France", "160M", "CW", "69"), Err("160m")),
        ]),
        // 69 twice, 00, 2A, FM, Germany and the United States. There is no
        // department 20.
        (51, 7, 357)
    );
    let dx = Entry::new("REF Contest, SSB", "US", "#");
    assert_eq!(
        dx.scores(&[
            (("F1AMXT", "France", "20M", "SSB", "69"), Ok(3)),
            (("FM5AMXT", "Martinique", "20M", "SSB", "FM"), Ok(1)),
            (("K1ABC/MM", "sea", "20M", "SSB", "3"), Ok(3)),
            (
                ("DL1AMXT", "Germany", "20M", "SSB", "004"),
                Err("only French stations")
            ),
        ]),
        (7, 2, 14)
    );
}

#[test]
fn ref_vhf_contests_count_french_stations_by_distance_and_place() {
    let name = "French Championship, VHF and up (Championnat de France THF)";
    let home = Entry::new(name, "France", "# JN18DU");
    let (points, _, total) = home.scores(&[
        // The same small square is one kilometre.
        (("F1AMXT", "France", "2M", "SSB", "001 JN18DU"), Ok(4)),
        (("DL1AMXT", "Germany", "2M", "SSB", "002 JN18DU"), Ok(1)),
        (
            ("F1AMXT/P", "France", "2M", "SSB", "003 JN18DU"),
            Err("dupe"),
        ),
        (("TK5AMXT", "Corsica", "70CM", "CW", "001 JN18DU"), Ok(12)),
        (("DL1AMXT", "Germany", "23CM", "SSB", "001 JN18DU"), Ok(5)),
        (("F1AMXT", "France", "3CM", "SSB", "001 JN18DU"), Ok(40)),
    ]);
    assert_eq!((points, total), (62, 62));
    let bands = ["2M", "70CM", "23CM", "3CM"];
    let times = bands.map(|b| home.session().band_times(Band::parse(b).unwrap()));
    assert_eq!(times, [1, 3, 5, 10]);
    let abroad = Entry::new(name, "Germany", "# JN18DU");
    abroad.scores(&[
        (("F1AMXT", "France", "2M", "SSB", "001 JN18DU"), Ok(1)),
        (
            ("DL1AMXT", "Germany", "2M", "SSB", "002 JN18DU"),
            Err("only French stations"),
        ),
    ]);
    let six = Entry::new(
        "DDFM 50 MHz Contest (French departments)",
        "France",
        "75 JN18DU",
    );
    assert_eq!(
        six.scores(&[
            (("F1AMXT", "France", "6M", "SSB", "69 JN25AA"), Ok(1)),
            (("F1AMXT", "France", "6M", "CW", "69 JN25AA"), Err("dupe")),
            (("F2AMXT", "France", "6M", "FM", "38 JN25BB"), Ok(1)),
            (("DL1AMXT", "Germany", "6M", "SSB", "13 JO62AA"), Ok(1)),
        ]),
        // Two departments and two squares.
        (3, 4, 12)
    );
}

#[test]
fn nevada_counts_all_vhf_bands_as_one() {
    let home = Entry::new("Nevada QSO Party", "US", "NVWAS");
    assert_eq!(
        home.scores(&[
            (("K1ABC", "US", "20M", "SSB", "EMA"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "EMA"), Ok(3)),
            (("K1ABC", "US", "20M", "RTTY", "EMA"), Ok(3)),
            (("K1ABC", "US", "2M", "FM", "EMA"), Ok(1)),
            // One contact on all VHF bands and in all modes.
            (("K1ABC", "US", "70CM", "FM", "EMA"), Err("dupe")),
            (("K1ABC", "US", "2M", "CW", "EMA"), Err("dupe")),
            (("K1AMXT/M", "US", "2M", "FM", "NVCLA"), Ok(1)),
            (("K1AMXT/M", "US", "70CM", "FM", "NVNYE"), Ok(1)),
            (("K1AMXT/M", "US", "70CM", "FM", "NVCLA"), Err("dupe")),
            (("W1AMXY", "US", "6M", "SSB", "EMA"), Ok(1)),
            (("DL1AMXT", "Germany", "20M", "CW", "DX"), Ok(3)),
            (("KH6AMXT", "Hawaii", "20M", "CW", "PAC"), Ok(3)),
            (("K1ABC", "US", "40M", "FT8", "EMA"), Err("FT8")),
        ]),
        // EMA, PAC and Germany on 20 m, EMA and two counties on VHF.
        (18, 6, 108)
    );
    let away = Entry::new("Nevada QSO Party", "US", "EMA");
    assert_eq!(
        away.scores(&[
            (("K1ABC", "US", "20M", "SSB", "NVWAS"), Ok(2)),
            (("K1ABC", "US", "40M", "SSB", "NVWAS"), Ok(2)),
            (("W1AMXY", "US", "40M", "SSB", "CT"), Err("in Nevada")),
        ]),
        (4, 2, 8)
    );
    let bad = away.qso(("K1ABC", "US", "20M", "SSB", "PA"));
    assert!(away.session().check(&bad).exchange.is_some());
}

#[test]
fn the_seventh_area_counts_states_and_the_others_its_counties() {
    let home = Entry::new("7th Call Area QSO Party", "US", "ORDES");
    assert_eq!(
        home.scores(&[
            (("K1ABC", "US", "20M", "SSB", "MA"), Ok(2)),
            (("K1ABC", "US", "20M", "RTTY", "MA"), Ok(4)),
            (("K1AMXT/M", "US", "20M", "CW", "UTRIC"), Ok(3)),
            (("K1AMXT/M", "US", "20M", "CW", "IDBEA"), Ok(3)),
            (("VE3AMXT", "Canada", "20M", "CW", "ON"), Ok(3)),
            (("DL1AMXT", "Germany", "20M", "CW", "DX"), Ok(3)),
            (("DL1AMXT", "Germany", "40M", "CW", "DX"), Ok(3)),
        ]),
        // MA, UT, ID, ON and Germany.
        (21, 5, 105)
    );
    let away = Entry::new("7th Call Area QSO Party", "US", "MA");
    assert_eq!(
        away.scores(&[
            (("K1AMXT/M", "US", "20M", "CW", "UTRIC"), Ok(3)),
            (("K1AMXT/M", "US", "20M", "CW", "UTRIC"), Err("dupe")),
            (("K1AMXT/M", "US", "20M", "CW", "UTBOX"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "CT"), Err("7th call area")),
        ]),
        (6, 2, 12)
    );
}

#[test]
fn indiana_counts_multipliers_in_each_mode() {
    let home = Entry::new("Indiana QSO Party", "US", "INMRN");
    assert_eq!(
        home.scores(&[
            (("K1ABC", "US", "20M", "SSB", "MA"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "MA"), Ok(2)),
            (("K1ABC", "US", "40M", "CW", "MA"), Ok(2)),
            (("W1AMXY", "US", "40M", "CW", "DC"), Ok(2)),
            (("K1AMXT", "US", "40M", "CW", "MD"), Ok(2)),
            (("N0CALL/M", "US", "40M", "CW", "INADA"), Ok(2)),
            (("DL1AMXT", "Germany", "20M", "CW", "DX"), Ok(2)),
        ]),
        // MA on phone. MA, Maryland and Adams County on CW.
        (14, 4, 56)
    );
    let away = Entry::new("Indiana QSO Party", "US", "MA");
    assert_eq!(
        away.scores(&[
            (("K1ABC", "US", "20M", "SSB", "INALL"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "INALL"), Ok(2)),
            (("W1AMXY", "US", "20M", "CW", "OH"), Err("in Indiana")),
        ]),
        (4, 2, 8)
    );
}

#[test]
fn oklahoma_counts_counties_states_and_countries_once() {
    let home = Entry::new("Oklahoma QSO Party", "US", "TUL");
    assert_eq!(
        home.scores(&[
            (("K1ABC", "US", "20M", "SSB", "MA"), Ok(2)),
            (("K1ABC", "US", "2M", "CW", "MA"), Ok(3)),
            (("K1AMXT", "US", "20M", "CW", "DC"), Ok(3)),
            (("N0CALL/M", "US", "20M", "RTTY", "ADA"), Ok(3)),
            // CT is the prefix of Portugal here, not Connecticut.
            (("CT1AMXT", "Portugal", "20M", "CW", "CT"), Ok(3)),
            (("KH6AMXT", "Hawaii", "20M", "CW", "HI"), Ok(3)),
        ]),
        // MA, MD, Adair County, Portugal and Hawaii.
        (17, 5, 85)
    );
    let away = Entry::new("Oklahoma QSO Party", "US", "MA");
    assert_eq!(
        away.scores(&[
            (("K1ABC/M", "US", "20M", "SSB", "PIT"), Ok(2)),
            (("K1ABC/M", "US", "20M", "SSB", "LAT"), Ok(2)),
            (("W1AMXY", "US", "20M", "CW", "TX"), Err("in Oklahoma")),
        ]),
        (4, 2, 8)
    );
}

#[test]
fn canadian_prairies_count_provinces_at_home_and_districts_away() {
    let home = Entry::new("Canadian Prairies QSO Party", "Canada", "RGQ");
    assert_eq!(
        home.scores(&[
            (("VE5AMXT", "Canada", "20M", "SSB", "RGW"), Ok(1)),
            (("VE5AMXU", "Canada", "20M", "SSB", "SKS"), Ok(1)),
            (("VE6AMXT", "Canada", "20M", "SSB", "EDC"), Ok(1)),
            (("K1ABC", "US", "20M", "CW", "MA"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "MA"), Ok(1)),
            (("DL1AMXT", "Germany", "20M", "CW", "DX"), Ok(1)),
            (("K1ABC", "US", "80M", "CW", "MA"), Err("80m")),
        ]),
        // Saskatchewan, Alberta and MA on 20 m, MA on 40 m.
        (6, 4, 24)
    );
    let away = Entry::new("Canadian Prairies QSO Party", "US", "MA");
    assert_eq!(
        away.scores(&[
            (("VE5AMXT", "Canada", "20M", "SSB", "RGW"), Ok(1)),
            (("VE5AMXT", "Canada", "20M", "SSB", "RGQ"), Ok(1)),
            (("VE5AMXT", "Canada", "40M", "SSB", "RGQ"), Ok(1)),
        ]),
        (3, 3, 9)
    );
}

#[test]
fn smirk_members_are_worth_two() {
    let entry = Entry::new("SMIRK Six Meter Contest", "US", "FN31");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "6M", "SSB", "FN42 1234"), Ok(2)),
            (("K1ABC", "US", "6M", "CW", "FN42 1234"), Ok(2)),
            (("K1ABC", "US", "6M", "FM", "FN42 1234"), Err("dupe")),
            (("W1AMXY", "US", "6M", "FT8", "FN42"), Ok(1)),
            (("K1AMXT", "US", "6M", "FT8", "EM12"), Ok(1)),
        ]),
        (6, 2, 12)
    );
}

#[test]
fn wapc_pays_by_band_and_twice_for_china() {
    let away = Entry::new("Worked All China Provinces Contest (WAPC), CW", "US", "#");
    assert_eq!(
        away.scores(&[
            (("BY1AMXT", "China", "20M", "CW", "BJ"), Ok(6)),
            (("BY1AMXT", "China", "40M", "CW", "BJ"), Ok(12)),
            (("BY1AMXT", "China", "80M", "CW", "BJ"), Ok(24)),
            (("VR2AMXT", "Hong Kong", "20M", "CW", "HK"), Ok(6)),
            (("K1ABC", "US", "20M", "CW", "1"), Ok(1)),
            (("DL1AMXT", "Germany", "10M", "CW", "2"), Ok(6)),
            (("K1ABC/MM", "sea", "10M", "CW", "3"), Ok(4)),
        ]),
        // On 20 m BJ, HK, China, Hong Kong and the United States. BJ and
        // China on 40 and 80 m. Germany on 10 m.
        (59, 10, 590)
    );
    let japan = Entry::new(
        "Worked All China Provinces Contest (WAPC), SSB",
        "Japan",
        "#",
    );
    japan.scores(&[
        (("BY1AMXT", "China", "15M", "SSB", "BJ"), Ok(2)),
        (("HL1AMXT", "Korea", "15M", "SSB", "4"), Ok(1)),
    ]);
    let home = Entry::new(
        "Worked All China Provinces Contest (WAPC), SSB",
        "Hong Kong",
        "HK",
    );
    home.scores(&[
        (("BY1AMXT", "China", "15M", "SSB", "BJ"), Ok(1)),
        (("JA1AMXT", "Japan", "80M", "SSB", "4"), Ok(4)),
        (("K1ABC", "US", "10M", "SSB", "4"), Ok(6)),
    ]);
}

#[test]
fn four_seasons_counts_the_best_two_of_three_rounds() {
    let mut entry = Entry::new("RCWC Four Seasons Contest", "US", "#");
    let contacts = [
        (("K1ABC", "US", "20M", "CW", "1"), Ok(1)),
        (("R1AMXT", "Russia", "20M", "CW", "PVBJH"), Ok(11)),
        (("R1AMXT", "Russia", "20M", "CW", "PVBJH"), Err("dupe")),
        (("R1AMXT", "Russia", "40M", "CW", "LDZXS"), Ok(11)),
        (("K1ABC", "US", "80M", "CW", "3"), Ok(1)),
    ];
    let contacts = |hours: [&'static str; 3]| -> Vec<Timed> {
        let hour = |band: &str| match band {
            "20M" => hours[0],
            "40M" => hours[1],
            _ => hours[2],
        };
        let timed =
            |(c, said): &(Contact, Result<u32, &'static str>)| ("20270104", hour(c.2), *c, *said);
        contacts.iter().map(timed).collect()
    };
    let rounds = contacts(["1130", "1630", "1930"]);
    assert_eq!(scores_over_time(&entry, &rounds), (24, 0, 23));
    entry.power = Some("Side-swiper, class A3 or B3");
    assert_eq!(scores_over_time(&entry, &rounds).2, 34);
    let mut between = entry.qso(("K1ABC", "US", "20M", "CW", "1"));
    between.qso_date = UtcDate::parse_adif("20270104").unwrap();
    between.time_on = UtcTime::parse_adif("1230").unwrap();
    assert!(entry.session().check(&between).not_counted.is_some());
}

#[test]
fn ua1dz_cup_counts_the_logarithm_of_the_distance() {
    let away = Entry::new("UA1DZ Memorial Cup, HF", "US", "FN31");
    assert_eq!(
        away.scores(&[
            // St Petersburg is taken to be in KO59: 6917 km.
            (("R1AMXT", "Russia", "20M", "CW", "SP05"), Ok(38)),
            (("R1AMXT", "Russia", "20M", "SSB", "SP05"), Ok(38)),
            (("R1DZ", "Russia", "20M", "CW", "SP05"), Ok(38)),
            (("K1ABC", "US", "20M", "CW", "FN31"), Ok(5)),
            (("DL1AMXT", "Germany", "20M", "CW", "JO62"), Ok(38)),
        ])
        .2,
        // One district, three contacts with it, one with R1DZ.
        157 + 300 + 3 * 50 + 100
    );
    let home = Entry::new("UA1DZ Memorial Cup, HF", "Russia", "LO31").signing("R1AMXT");
    assert_eq!(
        home.scores(&[
            (("R1DZ", "Russia", "20M", "CW", "SP05"), Ok(5)),
            (("R3DAMXT", "Russia", "20M", "CW", "KO85"), Ok(28)),
            (("K1ABC", "US", "20M", "CW", "FN31"), Ok(38)),
            (("K1ABC", "US", "40M", "CW", "FN31"), Ok(38)),
        ]),
        // Two regions and the United States on 20 m, and again on 40 m.
        (109, 4, 436)
    );
    let bad = away.qso(("R1AMXT", "Russia", "20M", "CW", "SP11"));
    assert!(away.session().check(&bad).exchange.is_some());
}

#[test]
fn wake_up_counts_kilometres_times_stations() {
    let entry = Entry::new("Wake-Up! QRP Sprint", "US", "001 QRP");
    let mut session = entry.session();
    let day = UtcDate::parse_adif("20270306").unwrap();
    for (time, call, band, dupe) in [
        ("0605", "K1ABC", "40M", false),
        ("0620", "K1ABC", "40M", true),
        ("0621", "K1ABC", "20M", false),
        ("0631", "K1ABC", "40M", false),
        ("0635", "W1AMXY", "40M", false),
    ] {
        let mut qso = entry.qso((call, "US", band, "CW", "002 QRP"));
        qso.qso_date = day;
        qso.time_on = UtcTime::parse_adif(time).unwrap();
        qso.set_adif_value("MY_GRIDSQUARE", Some("FN31"));
        qso.grid = Some(Grid::parse("EM12").unwrap());
        assert_eq!(session.log(qso).dupe, dupe, "{time}");
    }
    let score = session.score();
    assert_eq!((score.qsos, score.multipliers), (4, 2));
    // FN31 to EM12 is 2344 km.
    assert_eq!(score.points, 4 * 2344);
    assert_eq!(score.total, score.points as i64 * 2);
}

#[test]
fn original_qrp_counts_contest_stations_four_times() {
    let mut entry = Entry::new("Original QRP Contest", "Germany", "#/QRP");
    let contacts = [
        (("F1AMXT", "France", "80M", "CW", "001/VLP"), Ok(4)),
        (("F1AMXT", "France", "80M", "SSB", "002/VLP"), Ok(4)),
        (("G1AMXT", "England", "80M", "CW", ""), Ok(1)),
        (("IT9AMXT", "Sicily", "80M", "CW", "010/MP"), Ok(4)),
        (("I1AMXT", "Italy", "80M", "CW", "010/MP"), Ok(4)),
        (("F1AMXT", "France", "40M", "CW", "004/VLP"), Ok(4)),
    ];
    // Two each for France, Sicily and Italy, one for England, two on 40 m.
    assert_eq!(entry.scores(&contacts), (21, 9, 189));
    entry.power = Some("Transmitter of your own design, on every band");
    assert_eq!(entry.scores(&contacts).2, 245);
}

#[test]
fn world_scouts_score_by_class_and_count_federal_units() {
    let entry = Entry::new("CQ World Scouts Contest", "US", "DX");
    let mut session = entry.session();
    for (call, at, band, got, unit, points) in [
        ("PY5UEB", "Brazil", "20M", "WS", Some("PR"), 10),
        ("PY5UEB", "Brazil", "40M", "WS", Some("PR"), 10),
        ("PY1AMXT", "Brazil", "20M", "YL", Some("RJ"), 7),
        ("PY1AMXU", "Brazil", "20M", "GE", None, 5),
        ("K1ABC", "US", "20M", "DX", Some("MA"), 3),
    ] {
        let mut qso = entry.qso((call, at, band, "SSB", got));
        qso.state = unit.map(str::to_string);
        let seen = session.log(qso);
        assert_eq!((seen.points, seen.exchange), (points, None), "{call}");
    }
    let score = session.score();
    // PR twice, RJ, Brazil and the United States.
    assert_eq!((score.points, score.multipliers, score.total), (35, 5, 175));
}

#[test]
fn a_wrong_choice_of_parts_bands_or_squares_is_refused() {
    let refused = |name: &str, change: fn(&mut ContestDefinition), why: &str| {
        let mut definition = contest(name);
        assert_eq!(definition.check(), Ok(()));
        change(&mut definition);
        let said = definition.check().unwrap_err();
        assert!(said.contains(why), "{said}");
    };
    let seasons = "RCWC Four Seasons Contest";
    refused(seasons, |d| d.best_sums = Some(3), "bestSums");
    refused(seasons, |d| d.best_sums = Some(0), "bestSums");
    let nevada = "Nevada QSO Party";
    refused(nevada, |d| d.bands_as_one.push("7M".into()), "7M");
    refused(nevada, |d| d.band_sums = true, "bandsAsOne");
    let square = |d: &mut ContestDefinition| {
        let distance = d.scoring[0].distance.as_mut().unwrap();
        distance.places.insert("districts".into(), "ZZ".into());
    };
    refused("UA1DZ Memorial Cup, HF", square, "grid square");
}

#[test]
fn om_activity_pays_more_for_the_second_mode() {
    let entry = Entry::new("OM Activity Contest", "Slovakia", "#").signing("OM1AMXT");
    let contacts = [
        (("OK1AMXA", "Czechia", "80M", "CW", "001"), Ok(1)),
        (("OM2AMXA", "Slovakia", "80M", "CW", "002"), Ok(1)),
        (("OK1AMXA", "Czechia", "80M", "CW", "003"), Err("dupe")),
        (("OK1AMXA", "Czechia", "80M", "SSB", "004"), Ok(2)),
        (("OK1AMXB", "Czechia", "80M", "SSB", "005"), Ok(1)),
        (
            ("DL1AMXT", "Germany", "80M", "CW", "006"),
            Err("Slovak and Czech"),
        ),
    ];
    // A, B and the entrant's own T.
    assert_eq!(entry.scores(&contacts), (5, 3, 15));
    let mut session = entry.session();
    for (contact, _) in contacts {
        session.log(entry.qso(contact));
    }
    let bands: u64 = session.by_band().iter().map(|b| b.points).sum();
    let board: u64 = session.board().iter().map(|b| b.points).sum();
    let judged: u32 = session.judged().iter().filter_map(|j| j.points).sum();
    assert_eq!((bands, board, judged), (5, 5, 5));
}

#[test]
fn holyland_counts_areas_and_countries() {
    let name = "World Wide Holyland Contest";
    let away = Entry::new(name, "US", "#");
    assert_eq!(
        away.scores(&[
            (("4X1AMXT", "Israel", "20M", "CW", "F15RH"), Ok(8)),
            (("4X1AMXT", "Israel", "20M", "SSB", "F15RH"), Ok(8)),
            (("4X1AMXT", "Israel", "20M", "SSB", "F15RH"), Err("dupe")),
            // The same mobile from its next area signs another call.
            (("4X1AMXT/2", "Israel", "20M", "SSB", "H08HF"), Ok(8)),
            (("4X1AMXT", "Israel", "40M", "CW", "F15RH"), Ok(8)),
            (("F5ABC", "France", "20M", "CW", "001"), Ok(4)),
            (("VE3XYZ", "Canada", "20M", "CW", "001"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "001"), Ok(1)),
            (("F5ABD/MM", "sea", "20M", "CW", "001"), Ok(4)),
        ]),
        // Three areas, Israel twice, France, Canada and the United States.
        (43, 8, 344)
    );
    let home = Entry::new(name, "Israel", "E14TA").signing("4X1AMXT");
    assert_eq!(
        home.scores(&[
            (("4X1AMXA", "Israel", "20M", "CW", "F15RH"), Ok(1)),
            (("4X1AMXA", "Israel", "40M", "CW", "F15RH"), Ok(1)),
            (("JA1AMXT", "Japan", "20M", "CW", "001"), Ok(2)),
            (("K1ABC", "US", "20M", "CW", "001"), Ok(8)),
        ]),
        // One area for all bands, Israel twice, Japan and the United States.
        (12, 5, 60)
    );
}

#[test]
fn sacw_pays_by_zone_and_membership_within_south_america() {
    let name = "South America Integration Contest CW (SACW)";
    let contacts = [
        (("PY2AMXT", "Brazil", "40M", "CW", "15"), Ok(1)),
        (("LU1AMXT", "Argentina", "40M", "CW", "14"), Ok(2)),
        (("PY3AMXT", "Brazil", "40M", "CW", "M"), Ok(5)),
        (("PY3AMXT", "Brazil", "40M", "CW", "M"), Err("dupe")),
        (("PY3AMXT", "Brazil", "15M", "CW", "M"), Ok(5)),
        (("PY2AMXA", "Brazil", "40M", "CW", "QRP"), Ok(3)),
        (("PY2AMXB", "Brazil", "40M", "CW", "YL"), Ok(3)),
        (("PY2AMXC", "Brazil", "20M", "CW", "15"), Err("20m")),
        (("K1ABC", "US", "40M", "CW", "8"), Err("South America")),
    ];
    // Brazil twice and Argentina, with PY2, PY3 twice and LU1.
    let zone = Entry::new(name, "Brazil", "15").signing("PY1AMXT");
    assert_eq!(zone.scores(&contacts), (19, 7, 133));
    // A member sends M and keeps the zone for the points.
    let member = Entry::new(name, "Brazil", "M 15").signing("PY1AMXT");
    assert_eq!(member.scores(&contacts), (19, 7, 133));
    let written = member.contest.for_cabrillo(&[member.qso(contacts[0].0)]);
    assert_eq!(written[0].stx.as_deref(), Some("M"));
}

#[test]
fn samuel_morse_counts_each_country_once() {
    let entry = Entry::new("Samuel Morse Memorial Contest", "France", "27");
    assert_eq!(
        entry.scores(&[
            (("F5ABC", "France", "20M", "CW", "27"), Ok(1)),
            (("DL5ABC", "Germany", "20M", "CW", "28"), Ok(3)),
            (("DL5ABC", "Germany", "20M", "CW", "28"), Err("dupe")),
            (("DL5ABC", "Germany", "40M", "CW", "28"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "8"), Ok(5)),
            (("K1ABC", "US", "20M", "SSB", "8"), Err("SSB")),
        ]),
        (12, 3, 36)
    );
}

#[test]
fn phone_weekly_test_counts_locations_on_each_band() {
    let entry = Entry::new("Phone Weekly Test (Phone Fray)", "US", "SAM CT");
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "40M", "SSB", "BOB MA"), Ok(1)),
            (("K1ABC", "US", "40M", "SSB", "BOB MA"), Err("dupe")),
            (("K1ABC", "US", "80M", "SSB", "BOB MA"), Ok(1)),
            (("K3ABC", "US", "80M", "SSB", "ANN DC"), Ok(1)),
            (("VE3XYZ", "Canada", "80M", "SSB", "JIM ON"), Ok(1)),
            (("XE1ABC", "Mexico", "80M", "SSB", "ANA DX"), Ok(1)),
            (("F5ABC", "France", "80M", "SSB", "LUC DX"), Ok(1)),
            (("K1ABC", "US", "10M", "SSB", "BOB MA"), Err("10m")),
        ]),
        // MA twice, DC, ON and Mexico. France is no multiplier.
        (6, 5, 30)
    );
}

#[test]
fn ybdxpi_ft8_pays_more_for_members() {
    let entry = Entry::new(
        "YB DXing Passion Islands (YBDXPI) FT8 Contest",
        "US",
        "FN31",
    );
    assert_eq!(
        entry.scores(&[
            (("K1ABC", "US", "20M", "FT8", "FN42"), Ok(1)),
            (("VE3XYZ", "Canada", "20M", "FT8", "FN03"), Ok(2)),
            (("YB1AMXT", "Indonesia", "20M", "FT8", "OI33"), Ok(3)),
            (("YB1AMXA", "Indonesia", "20M", "FT8", "OI33 M"), Ok(5)),
            (
                ("YB1AMXA", "Indonesia", "20M", "FT8", "OI33 M"),
                Err("dupe")
            ),
            (("YB1AMXA", "Indonesia", "40M", "FT8", "OI33 M"), Ok(5)),
            (("YB1AMXA", "Indonesia", "40M", "FT4", "OI33 M"), Err("FT4")),
        ]),
        // K1, VE3 and YB1 with their countries, and YB1 again on 40 m.
        (16, 8, 128)
    );
}

#[test]
fn lighthouse_events_check_the_exchange_and_keep_no_score() {
    let winter = Entry::new("Lighthouse Christmas Lights", "US", "SAM CT");
    assert_eq!(
        winter.scores(&[
            (("K1ABC", "US", "17M", "SSB", "1234 MA"), Ok(0)),
            (("W1AMXY", "US", "40M", "CW", "USA-001 ME"), Ok(0)),
            (("F5ABC", "France", "20M", "CW", "LUC"), Err("missing")),
        ]),
        (0, 0, 0)
    );
    let spring = Entry::new("Lighthouse Spring Lights QSO Party", "US", "CT");
    assert_eq!(
        spring.scores(&[
            (("K1ABC", "US", "20M", "SSB", "MA"), Ok(0)),
            (("W1AMXY", "US", "40M", "CW", "12 USA-001"), Ok(0)),
            (("F5ABC", "France", "20M", "CW", "7"), Err("lighthouse")),
            (("K1ABC", "US", "17M", "SSB", "MA"), Err("17m")),
        ]),
        (0, 0, 0)
    );
}

#[test]
fn nebraska_counts_places_once_and_multiplies_by_power() {
    let name = "Nebraska QSO Party";
    let mut away = Entry::new(name, "US", "CT");
    let contacts = [
        (("K0ABC", "US", "40M", "CW", "DGLS"), Ok(3)),
        (("K0ABC", "US", "40M", "SSB", "DGLS"), Ok(2)),
        (("K0ABC", "US", "40M", "RTTY", "DGLS"), Ok(1)),
        (("K0ABC", "US", "40M", "CW", "DGLS"), Err("dupe")),
        // A mobile counts again from its next county.
        (("K0ABC", "US", "40M", "CW", "SARP"), Ok(3)),
        (("K0ABC", "US", "40M", "FT8", "DGLS"), Err("FT8")),
        (("K1ABC", "US", "40M", "CW", "MA"), Err("Nebraska")),
        // The section manager's station brings 100 points once.
        (("KA0BOJ", "US", "20M", "CW", "LNCS"), Ok(3)),
        (("KA0BOJ", "US", "40M", "CW", "LNCS"), Ok(3)),
    ];
    assert_eq!(away.scores(&contacts), (15, 3, 145));
    away.power = Some("QRP, 5 watts or less");
    assert_eq!(away.scores(&contacts), (15, 3, 325));
    let mut moon = away.qso(("K0ABD", "US", "70CM", "CW", "DGLS"));
    moon.set_adif_value("PROP_MODE", Some("SAT"));
    assert_eq!(away.session().check(&moon).points, 4);

    let home = Entry::new(name, "US", "DGLS");
    assert_eq!(
        home.scores(&[
            (("K0ABC", "US", "40M", "CW", "SARP"), Ok(3)),
            (("K1ABC", "US", "40M", "CW", "MA"), Ok(3)),
            (("K1ABC", "US", "20M", "CW", "MA"), Ok(3)),
            (("VE3XYZ", "Canada", "20M", "CW", "ON"), Ok(3)),
            (("KH6ABC", "Hawaii", "20M", "CW", "HI"), Ok(3)),
            (("F5ABC", "France", "20M", "SSB", "DX"), Ok(2)),
        ]),
        // SARP, MA, ON, HI and France.
        (17, 5, 85)
    );
}

#[test]
fn du3my_counts_zip_codes_and_two_letter_prefixes() {
    let entry = Entry::new("DU3MY Memorial Contest", "Philippines", "2000").signing("DU3AMXT");
    assert_eq!(
        entry.scores(&[
            (("DU1AMXT", "Philippines", "2M", "FM", "1000"), Ok(1)),
            (("DU1AMXT", "Philippines", "2M", "SSB", "1000"), Ok(3)),
            (("DU1AMXT", "Philippines", "2M", "FM", "1000"), Err("dupe")),
            (("DU3AMXA", "Philippines", "6M", "FM", "2000"), Ok(5)),
            (("4F1AMXT", "Philippines", "70CM", "CW", "1000"), Ok(7)),
            (("DW1AMXT", "Philippines", "40M", "SSB", "0900"), Ok(5)),
            (("JA1AMXT", "Japan", "40M", "SSB", "0000"), Ok(5)),
            (("DU1AMXT", "Philippines", "40M", "FT8", "1000"), Err("FT8")),
        ]),
        // Three ZIP codes, with DU, 4F and DW.
        (26, 6, 156)
    );
}

#[test]
fn north_dakota_counts_places_once_and_takes_two_digital_modes() {
    let name = "North Dakota QSO Party";
    let away = Entry::new(name, "US", "CT");
    assert_eq!(
        away.scores(&[
            (("K0ABC", "US", "40M", "CW", "CSS"), Ok(1)),
            (("K0ABC", "US", "40M", "SSB", "CSS"), Ok(1)),
            (("K0ABC", "US", "40M", "RTTY", "CSS"), Ok(1)),
            (("K0ABC", "US", "40M", "PSK31", "CSS"), Err("dupe")),
            (("K0ABD", "US", "40M", "PSK31", "BRN"), Ok(1)),
            (("K0ABC", "US", "40M", "FT8", "CSS"), Err("RTTY or PSK")),
            // A mobile counts again from its next county.
            (("K0ABC", "US", "40M", "CW", "TRL"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "MA"), Err("North Dakota")),
        ]),
        (5, 3, 15)
    );
    let home = Entry::new(name, "US", "CSS");
    assert_eq!(
        home.scores(&[
            (("K0ABC", "US", "40M", "CW", "CSS"), Ok(1)),
            (("K1ABC", "US", "40M", "CW", "MA"), Ok(1)),
            (("K1ABC", "US", "2M", "FM", "MA"), Ok(1)),
            (("K3ABC", "US", "40M", "CW", "DC"), Ok(1)),
            (("VE3XYZ", "Canada", "20M", "CW", "ON"), Ok(1)),
            // Another country is a point and no multiplier.
            (("F5ABC", "France", "20M", "SSB", "DX"), Ok(1)),
        ]),
        (6, 4, 24)
    );
}

#[test]
fn labre_rs_pays_double_for_its_own_state() {
    let entry = Entry::new("LABRE-RS Digi Contest", "US", "FN31");
    assert_eq!(
        entry.scores(&[
            (("PY3AMXT", "Brazil", "20M", "FT8", "GF49"), Ok(2)),
            (("PY3AMXT", "Brazil", "20M", "FT4", "GF49"), Ok(2)),
            (("PY3AMXT", "Brazil", "20M", "FT8", "GF49"), Err("dupe")),
            (("PU3AMXT", "Brazil", "40M", "FT8", "GF49"), Ok(2)),
            (("PY2AMXT", "Brazil", "20M", "FT8", "GG66"), Ok(1)),
            // Area 3 of another country is not the state.
            (("K3ABC", "US", "20M", "FT8", "FM19"), Ok(1)),
            (("K3ABC", "US", "20M", "CW", "FM19"), Err("CW")),
        ]),
        // GF, GG and FM on 20 meters, and GF on 40.
        (8, 4, 32)
    );
}

#[test]
fn venezuela_counts_its_states_on_each_band() {
    let entry = Entry::new("Venezuela National HF Contest", "Venezuela", "CA").signing("YV4AMXT");
    assert_eq!(
        entry.scores(&[
            (("YV5AMXT", "Venezuela", "40M", "SSB", "DC"), Ok(1)),
            (("YV5AMXT", "Venezuela", "80M", "SSB", "DC"), Ok(1)),
            (("YV5AMXT", "Venezuela", "40M", "SSB", "DC"), Err("dupe")),
            (("YV5AMXA", "Venezuela", "40M", "SSB", "DC"), Ok(1)),
            (("YV7AMXA", "Venezuela", "40M", "SSB", "NE"), Ok(1)),
            (("K1ABC", "US", "40M", "SSB", "CA"), Err("Venezuela")),
        ]),
        (4, 3, 12)
    );
}

#[test]
fn worked_all_counties_counts_counties_and_countries_by_band_and_mode() {
    let entry = Entry::new("Worked All States / Counties QSO Party", "US", "");
    let from = |contact: Contact, county: &str| {
        let mut qso = entry.qso(contact);
        qso.set_adif_value("CNTY", Some(county));
        qso
    };
    let k1 = ("K1ABC", "US", "20M", "CW", "");
    let mut session = entry.session();
    assert_eq!(session.log(from(k1, "MA,Middlesex")).points, 1);
    assert!(session.log(from(k1, "MA,Middlesex")).dupe);
    // The same name in another state is another county.
    let jersey = ("K2ABC", "US", "20M", "CW", "");
    session.log(from(jersey, "NJ,Middlesex"));
    session.log(from(("K1ABC", "US", "20M", "RTTY", ""), "MA,Middlesex"));
    session.log(entry.qso(("F5ABC", "France", "20M", "CW", "")));
    // Without a county in the record it is a point and the country.
    session.log(entry.qso(("K3ABC", "US", "40M", "SSB", "")));
    let wrong_band = session.log(entry.qso(("K3ABC", "US", "30M", "CW", "")));
    assert!(wrong_band.not_counted.is_some());
    // A mobile counts again from its next county.
    let mobile = ("K4ABC/M", "US", "20M", "CW", "");
    session.log(from(mobile, "GA,Cobb"));
    assert!(!session.log(from(mobile, "GA,Bartow")).dupe);
    assert!(session.log(from(mobile, "GA,Bartow")).dupe);
    let score = session.score();
    // Four counties and two countries in CW, a county and a country in
    // RTTY, and a country in phone.
    assert_eq!((score.points, score.multipliers, score.total), (7, 9, 63));
}

#[test]
fn ross_hull_adds_the_seven_best_days() {
    let entry = Entry::new(
        "Ross Hull Memorial VHF-UHF Contest",
        "Australia",
        "1 QF22NE",
    )
    .signing("VK3AMXT");
    let rules = entry
        .contest
        .rules_claiming(EntryClass::default(), &Claims::default());
    assert_eq!(rules.best_days, Some(7));
    let on = |day: u32, contact: Contact| {
        let mut qso = entry.qso(contact);
        qso.qso_date = UtcDate::parse_adif(&format!("202701{day:02}")).unwrap();
        qso
    };
    let mut session = entry.session();
    // The same square is up to 99 km: one point times the band.
    let near = |band| ("VK3AMXA", "Australia", band, "SSB", "1 QF22NE");
    for (band, points) in [("6M", 2), ("2M", 3), ("70CM", 5), ("23CM", 8), ("13CM", 10)] {
        assert_eq!(session.log(on(1, near(band))).points, points, "{band}");
    }
    assert!(session.log(on(1, near("2M"))).dupe);
    // About 712 km to Sydney is eight points, times three.
    let far = ("VK2AMXT", "Australia", "2M", "CW", "2 QF56OD");
    assert_eq!(session.log(on(2, far)).points, 24);
    // One day later the station counts again.
    for day in 3..=8 {
        assert_eq!(session.log(on(day, near("6M"))).points, 2);
    }
    let score = session.score();
    // Eight days were worked, and the least of them does not count.
    assert_eq!((score.points, score.total), (28 + 24 + 12, 28 + 24 + 10));
}

#[test]
fn moscow_counts_its_stations_oblasts_and_countries() {
    let cw = Entry::new("Moscow Championship, CW", "Russia", "001M");
    assert_eq!(
        cw.scores(&[
            (("R1AMXT", "Russia", "80M", "CW", "004L"), Ok(1)),
            (("R1AMXT", "Russia", "80M", "CW", "005L"), Err("dupe")),
            (("R1AMXT", "Russia", "40M", "CW", "006L"), Ok(1)),
            (("EW1AMXT", "Belarus", "40M", "CW", "003"), Ok(1)),
        ]),
        (3, 0, 3)
    );
    let mixed = Entry::new("Moscow Championship, mixed", "Russia", "001 SP").at("0500");
    let contacts = [
        (("R3AMXT", "Russia", "80M", "CW", "001 MA"), Ok(4)),
        (("R3AMXT", "Russia", "80M", "SSB", "002 MA"), Ok(4)),
        (("R3AMXA", "Russia", "80M", "CW", "003 MA"), Ok(4)),
        (("R3DMXT", "Russia", "80M", "CW", "001 MO"), Ok(2)),
        (("R3DMXT", "Russia", "80M", "CW", "002 MO"), Err("dupe")),
        (("EW1AMXT", "Belarus", "80M", "CW", "001 DX"), Ok(2)),
        (("EW1AMXT", "Belarus", "40M", "CW", "002 DX"), Ok(2)),
    ];
    // Two Moscow stations, an oblast and a country on 80, a country on 40.
    assert_eq!(mixed.scores(&contacts), (18, 5, 90));
    let mut session = mixed.session();
    let again = ("R3AMXT", "Russia", "80M", "CW", "001 MA");
    session.log(mixed.qso(again));
    let later = Entry::new("Moscow Championship, mixed", "Russia", "009 SP").at("0530");
    assert!(!session.log(later.qso(again)).dupe);
}

#[test]
fn smolensk_multiplies_by_its_own_stations() {
    let name = "Smolensk HF Cup (R3L)";
    let away = Entry::new(name, "Russia", "001").at("1710");
    assert_eq!(
        away.scores(&[
            (("R3LMXT", "Russia", "80M", "SSB", "001 SM"), Ok(1)),
            (("R3LMXT", "Russia", "40M", "SSB", "002 SM"), Ok(1)),
            (("R3LMXT", "Russia", "40M", "SSB", "003 SM"), Err("dupe")),
            (("R4AMXT", "Russia", "40M", "SSB", "001"), Ok(1)),
            (("R4AMXT", "Russia", "40M", "CW", "002"), Err("SSB counts")),
        ]),
        (3, 2, 6)
    );
    // In the next half hour the same station counts again, also as a multiplier.
    let mut session = away.session();
    let smolensk = ("R3LMXT", "Russia", "80M", "SSB", "001 SM");
    session.log(away.qso(smolensk));
    let later = Entry::new(name, "Russia", "002").at("1730");
    session.log(later.qso(smolensk));
    let score = session.score();
    assert_eq!((score.points, score.multipliers, score.total), (2, 2, 4));
    let home = Entry::new(
        "Smolensk HF Cup (R3L), stations in the oblast",
        "Russia",
        "001",
    )
    .at("1810");
    assert_eq!(
        home.scores(&[
            (("R3LMXT", "Russia", "80M", "CW", "001"), Ok(1)),
            (("R4AMXT", "Russia", "80M", "CW", "001"), Ok(1)),
        ])
        .2,
        2
    );
}

#[test]
fn r6h_counts_each_station_once_as_a_multiplier() {
    let mixed = Entry::new("R6H Championship, mixed", "Russia", "001").at("1210");
    assert_eq!(
        mixed.scores(&[
            (("R6HMXT", "Russia", "80M", "CW", "001"), Ok(1)),
            (("R6HMXT", "Russia", "80M", "SSB", "002"), Ok(1)),
            (("R6HMXT", "Russia", "40M", "CW", "003"), Ok(1)),
            (("R6HMXT", "Russia", "40M", "CW", "004"), Err("dupe")),
            (("R4AMXT", "Russia", "40M", "CW", "001"), Ok(1)),
        ]),
        (4, 2, 8)
    );
    // The two modes are scored apart: 2 x 1 in SSB and 1 x 1 in CW.
    let name = "R6H Championship, SSB and CW";
    let ssb = Entry::new(name, "Russia", "001").at("1510");
    let cw = Entry::new(name, "Russia", "003").at("1710");
    let mut session = ssb.session();
    session.log(ssb.qso(("R6HMXT", "Russia", "80M", "SSB", "001")));
    session.log(ssb.qso(("R6HMXT", "Russia", "40M", "SSB", "002")));
    session.log(cw.qso(("R6HMXT", "Russia", "80M", "CW", "003")));
    let early = session.log(ssb.qso(("R6HMXT", "Russia", "40M", "CW", "004")));
    assert!(early.not_counted.is_some());
    assert_eq!(session.score().total, 3);
}

#[test]
fn podkarpackie_adds_one_to_its_multipliers() {
    let entry = Entry::new("SP-PK Contest", "Poland", "AB");
    assert_eq!(
        entry.scores(&[
            (("SP8PRZ", "Poland", "80M", "CW", "K"), Ok(20)),
            (("SP8AMXT", "Poland", "80M", "CW", "KLN"), Ok(5)),
            (("SP8AMXT", "Poland", "80M", "SSB", "KLN"), Ok(5)),
            (("SP8AMXT", "Poland", "80M", "SSB", "KLN"), Err("dupe")),
            (("SP5AMXT", "Poland", "80M", "SSB", "WA"), Ok(1)),
            (("DL1AMXT", "Germany", "80M", "CW", "001"), Ok(1)),
        ]),
        // The organizer, one county and the one that is added.
        (32, 3, 96)
    );
    // Without a station of the region the points count once.
    assert_eq!(
        entry.scores(&[(("SP5AMXT", "Poland", "80M", "SSB", "WA"), Ok(1))]),
        (1, 1, 1)
    );
}

#[test]
fn dig_pa_counts_a_station_once() {
    let entry = Entry::new("DIG Netherlands Contest (DIG-PA)", "Netherlands", "1234");
    assert_eq!(
        entry.scores(&[
            (("PA3AMXT", "Netherlands", "80M", "SSB", "2345"), Ok(10)),
            (("PA3AMXT", "Netherlands", "80M", "CW", "2345"), Err("dupe")),
            (("DL1AMXT", "Germany", "80M", "CW", "345"), Ok(10)),
            (("DL2AMXT", "Germany", "80M", "CW", ""), Ok(1)),
        ]),
        // Two members and two countries.
        (21, 4, 84)
    );
}

#[test]
fn yo_digital_has_four_quarters_in_each_mode() {
    let first = Entry::new("YO Digital Contest, BPSK63", "Romania", "001").at("1600");
    let yo = ("YO4AMXT", "Romania", "80M", "BPSK63", "001");
    assert_eq!(
        first.scores(&[
            (yo, Ok(1)),
            (yo, Err("dupe")),
            (("YO5AMXT", "Romania", "80M", "RTTY", "001"), Err("RTTY")),
        ]),
        (1, 0, 1)
    );
    let next = Entry::new("YO Digital Contest, BPSK63", "Romania", "002").at("1615");
    let mut session = first.session();
    session.log(first.qso(yo));
    assert!(!session.log(next.qso(yo)).dupe);
    let rtty = Entry::new("YO Digital Contest, RTTY", "Romania", "001");
    assert_eq!(
        rtty.scores(&[(("YO4AMXT", "Romania", "80M", "RTTY", "001"), Ok(1))])
            .2,
        1
    );
}

#[test]
fn worked_all_provinces_counts_provinces_and_clubs_on_each_band() {
    let name = "Worked All Provinces of the Netherlands (VRZA WAP)";
    let entry = Entry::new(name, "Netherlands", "001 ZL").at("1430");
    let contacts = [
        (("PA3AMXT", "Netherlands", "2M", "SSB", "001 GR"), Ok(10)),
        (
            ("PA3AMXT", "Netherlands", "2M", "FM", "002 GR"),
            Err("dupe"),
        ),
        (("PA3AMXT", "Netherlands", "70CM", "FM", "003 GR"), Ok(10)),
        // A club station is a multiplier besides its province.
        (("PI4GN", "Netherlands", "2M", "SSB", "001 GR"), Ok(10)),
        (("DL1AMXT", "Germany", "2M", "CW", "001 JO31"), Ok(1)),
    ];
    assert_eq!(entry.scores(&contacts), (31, 3, 93));
    // After 1700 the station counts again, and its province does not.
    let mut session = entry.session();
    let pa = ("PA3AMXT", "Netherlands", "2M", "SSB", "001 GR");
    session.log(entry.qso(pa));
    session.log(Entry::new(name, "Netherlands", "002 ZL").at("1700").qso(pa));
    let score = session.score();
    assert_eq!((score.points, score.multipliers, score.total), (20, 1, 20));
}

#[test]
fn popov_cup_pays_for_each_kilometre() {
    let entry = Entry::new("Popov Cup, VHF", "Russia", "001 LO88DA").at("1500");
    let mut session = entry.session();
    let near = ("R9FMXT", "Russia", "2M", "FM", "001 LO88DA");
    assert_eq!(session.log(entry.qso(near)).points, 4);
    let by_cw = ("R9FMXT", "Russia", "2M", "CW", "002 LO88DA");
    assert!(session.log(entry.qso(by_cw)).dupe);
    // One degree of latitude is 111 km.
    let north = ("R9FMXA", "Russia", "2M", "SSB", "001 LO89DA");
    assert_eq!(session.log(entry.qso(north)).points, 111);
    let between = Entry::new("Popov Cup, VHF", "Russia", "003 LO88DA").at("1800");
    assert!(session.log(between.qso(near)).not_counted.is_some());
    let morning = Entry::new("Popov Cup, VHF", "Russia", "003 LO88DA").at("0200");
    let mut again = morning.qso(near);
    again.qso_date = UtcDate::parse_adif("20270103").unwrap();
    assert_eq!(session.log(again).points, 4);
    assert_eq!(session.score().total, 119);
}
