//! The contests that come with the logbook, each scored with made-up calls
//! by the example or the wording of its sponsor's rules.

use std::collections::BTreeSet;

use fathomlogger_core::{
    builtin_contests, Band, Callsign, Claims, ContestDefinition, ContestSession, EntryClass, Home,
    Mode, Qso, UtcDate, UtcTime,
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
    station: Option<&'static str>,
    power: Option<&'static str>,
}

impl Entry {
    fn new(name: &str, from: &'static str, sent: &'static str) -> Self {
        Self {
            contest: contest(name),
            from,
            sent,
            station: None,
            power: None,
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
            prefix: prefix.into(),
            continent: continent.into(),
        });
        ContestSession::new(rules)
    }

    fn qso(&self, contact: Contact) -> Qso {
        let (call, at, band, mode, received) = contact;
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20270102").unwrap(),
            UtcTime::parse_adif("1944").unwrap(),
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
    fn scores(&self, contacts: &[(Contact, Result<u32, &str>)]) -> (u64, usize, u64) {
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
        assert!(!definition.parts.is_empty(), "{name}");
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
