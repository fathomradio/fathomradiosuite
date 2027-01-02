//! What to say next in an ordinary contact.
//!
//! This only suggests a text. Who sends it, and whether one press carries a
//! contact through, is decided elsewhere.

use super::message::{is_grid, pack, unpack, CallBook};
use crate::jt;

/// What is exchanged in place of a report. Tables 1 and 2 of the QEX article
/// give these their own forms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Contest {
    /// The four character grid.
    Grid,
    /// Transmitters with their class, and the section: `2A CT`.
    FieldDay,
    /// A report, and the state, province or a number: `CT` or `0012`.
    Roundup,
    /// European VHF: a report, a serial number and the six character grid, in
    /// a message of their own after both grids: `570007 JO22DB`.
    EuVhf,
}

impl Contest {
    /// The contest a CQ asks for.
    fn of_cq(word: &str) -> Option<Self> {
        match word {
            "TEST" | "WW" => Some(Self::Grid),
            "FD" => Some(Self::FieldDay),
            "RU" => Some(Self::Roundup),
            _ => None,
        }
    }

    fn cq_word(self) -> &'static str {
        match self {
            Self::Grid | Self::EuVhf => "TEST",
            Self::FieldDay => "FD",
            Self::Roundup => "RU",
        }
    }
}

/// An answer to a message.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Reply {
    /// The station it goes to.
    pub to: String,
    pub text: String,
}

/// Who is on the air here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    call: String,
    /// The first four characters.
    grid: Option<String>,
    /// All six, where they are known.
    place: Option<String>,
    /// The contest that is on, for a CQ and for what follows it.
    contest: Option<Contest>,
    /// What this station sends in it.
    exchange: Option<String>,
    /// For JT65, JT9 and JT4, which have other reports and no contests.
    slow: bool,
}

impl Station {
    /// # Errors
    ///
    /// There is no call, or one that cannot be sent.
    pub fn new(call: &str, grid: &str) -> Result<Self, String> {
        let call = call.trim().to_uppercase();
        if call.is_empty() {
            return Err("set your callsign first".into());
        }
        let place: String = grid.trim().to_uppercase().chars().take(6).collect();
        let grid: String = place.chars().take(4).collect();
        let station = Self {
            call,
            grid: (grid.len() == 4).then_some(grid),
            place: is_grid(&place, 6).then_some(place),
            contest: None,
            exchange: None,
            slow: false,
        };
        station.cq()?;
        Ok(station)
    }

    /// Take part in `contest`, if there is one, and send `exchange` in those
    /// that ask for more than the grid.
    #[must_use]
    pub fn in_contest(mut self, contest: Option<Contest>, exchange: &str) -> Self {
        let words: Vec<String> = exchange.split_whitespace().map(str::to_uppercase).collect();
        self.contest = contest;
        self.exchange = (!words.is_empty()).then(|| words.join(" "));
        self
    }

    /// Write messages for JT65, JT9 and JT4 from here on.
    #[must_use]
    pub fn slow(mut self) -> Self {
        self.slow = true;
        self.contest = None;
        self
    }

    /// The first text that can be sent.
    fn fits(&self, tries: &[String]) -> Option<String> {
        if self.slow {
            let mut tries = tries.iter().map(|text| text.trim());
            let same = |text: &&str| {
                let bits = jt::message::pack(text).ok();
                bits.and_then(jt::message::unpack).as_deref() == Some(*text)
            };
            return tries.find(same).map(str::to_string);
        }
        fits(tries)
    }

    /// A call to anyone.
    ///
    /// # Errors
    ///
    /// The call cannot be sent.
    pub fn cq(&self) -> Result<String, String> {
        let grid = self.grid.as_deref().unwrap_or("");
        let cq = match self.contest {
            Some(contest) => format!("CQ {}", contest.cq_word()),
            None => "CQ".into(),
        };
        self.fits(&[
            format!("{cq} {} {grid}", self.call),
            format!("{cq} {}", self.call),
            format!("CQ {}", self.call),
        ])
        .ok_or_else(|| format!("{} is not a callsign these modes can send", self.call))
    }

    /// What this station sends in `contest` to one it hears at `snr_db`.
    fn sends(&self, contest: Contest, snr_db: f32) -> Result<String, String> {
        let own = self.exchange.as_deref();
        match contest {
            Contest::Grid => {
                let grid = self.grid.clone();
                grid.ok_or_else(|| "this contest needs your grid, so set it first".into())
            }
            Contest::FieldDay => own
                .map(str::to_string)
                .ok_or_else(|| "set your exchange first, such as 1D CT".into()),
            Contest::Roundup => {
                let own = own.ok_or("set your exchange first, such as CT or 0012")?;
                // The form has 529 to 599. A step of 4 dB from -24 dB on
                // spreads them over what these modes hear.
                let strength = 2.0 + ((snr_db + 24.0) / 4.0).clamp(0.0, 7.0).round();
                Ok(format!("5{strength}9 {own}"))
            }
            Contest::EuVhf => {
                let place = self.place.as_deref();
                let place = place.ok_or("this contest needs all six characters of your grid")?;
                // The number is the first word of digits, whatever else is exchanged.
                let digits = |word: &&str| word.bytes().all(|b| b.is_ascii_digit());
                let number = own.and_then(|own| own.split(' ').find(digits));
                let number: u16 = number
                    .and_then(|n| n.parse().ok())
                    .filter(|n| (1..=2_047).contains(n))
                    .ok_or("set your serial number first, from 1 to 2047")?;
                let strength = 2.0 + ((snr_db + 24.0) / 4.0).clamp(0.0, 7.0).round();
                Ok(format!("5{strength}{number:04} {place}"))
            }
        }
    }

    /// The usual answer to `heard`, which came in at `snr_db`.
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub fn reply(&self, heard: &str, snr_db: f32) -> Result<Reply, String> {
        let words: Vec<&str> = heard.split_whitespace().collect();
        if words.contains(&"<...>") {
            return Err("this callsign has not been heard in full yet".into());
        }
        let plain = |word: &str| word.trim_matches(['<', '>']).to_string();
        let strongest = if self.slow { -1.0 } else { 49.0 };
        let report = format!("{:+03.0}", snr_db.round().clamp(-30.0, strongest));
        let over = if self.slow { "RRR" } else { "RR73" };
        if words.first() == Some(&"CQ") {
            // CQ, perhaps a word for whom it is, the call, perhaps a grid.
            let call = |word: &&str| {
                let word = plain(word);
                word.len() > 2
                    && word.bytes().any(|b| b.is_ascii_digit())
                    && word.bytes().any(|b| b.is_ascii_uppercase())
            };
            let first = words[1..].iter().find(|word| call(word));
            let to = plain(first.ok_or("this CQ has no callsign")?);
            let asked = words.get(1).and_then(|word| Contest::of_cq(word));
            return match asked.or(self.contest).filter(|_| !self.slow) {
                // Both grids come before the numbers there.
                Some(Contest::EuVhf) => self.answer(to, &[&self.sends(Contest::Grid, snr_db)?]),
                Some(contest) => self.answer(to, &[&self.sends(contest, snr_db)?]),
                None => self.answer(to, &[self.grid.as_deref().unwrap_or(""), ""]),
            };
        }
        // Two stations at once: the contact with the first is over, and the
        // second gets its report.
        if let [first, "RR73;", second, from, _] = words.as_slice() {
            return if plain(first) == self.call {
                Err("this contact is complete".into())
            } else if plain(second) == self.call {
                self.answer(plain(from), &[&format!("R{report}")])
            } else {
                Err(format!("this message is not for {}", self.call))
            };
        }
        // Thanks to the station before, and a new contact.
        let words = words.strip_prefix(&["TU;"]).unwrap_or(&words);
        let [us, to, rest @ ..] = words else {
            return Err("this is no message between two stations".into());
        };
        if plain(us) != self.call {
            return Err(format!("this message is not for {}", self.call));
        }
        let number = |word: &str| {
            let digits = word.strip_prefix(['+', '-']);
            digits.is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        };
        let to = plain(to);
        let next = match rest {
            [] => match self.contest {
                Some(contest) => self.sends(contest, snr_db)?,
                None => report,
            },
            ["RR73" | "RRR"] => "73".into(),
            ["73"] => return Err("this contact is complete".into()),
            [word] if number(word) => format!("R{report}"),
            [word] if word.strip_prefix('R').is_some_and(number) => over.into(),
            ["R", grid] if is_grid(grid, 4) => "RR73".into(),
            [grid] if is_grid(grid, 4) => match self.contest {
                Some(Contest::Grid) => format!("R {}", self.sends(Contest::Grid, snr_db)?),
                Some(contest) => self.sends(contest, snr_db)?,
                None => report,
            },
            rest => match form_of(&to, &self.call, rest) {
                Some((_, true)) => "RR73".into(),
                Some((contest, false)) => format!("R {}", self.sends(contest, snr_db)?),
                None => return Err("this is no ordinary message, so write the answer".into()),
            },
        };
        self.answer(to, &[&next])
    }

    /// `to`, this call and the first of `ends` that can be sent. A call that
    /// is too long for both to be whole goes as a code, in brackets.
    fn answer(&self, to: String, ends: &[&str]) -> Result<Reply, String> {
        let me = &self.call;
        let tries: Vec<String> = ends
            .iter()
            .flat_map(|end| {
                [
                    format!("{to} {me} {end}"),
                    format!("{to} <{me}> {end}"),
                    format!("<{to}> {me} {end}"),
                    format!("<{to}> <{me}> {end}"),
                ]
            })
            .collect();
        match self.fits(&tries) {
            Some(text) => Ok(Reply { to, text }),
            // An exchange that has no form is the likelier reason.
            None if ends.iter().any(|end| end.contains(' ')) => Err(format!(
                "{} is not an exchange these modes can send",
                ends.join(" ")
            )),
            None => Err(format!("{to} and {me} do not fit in one message")),
        }
    }
}

/// The contest whose form `rest` has, and whether it confirms an exchange.
fn form_of(to: &str, from: &str, rest: &[&str]) -> Option<(Contest, bool)> {
    let rest_words = rest.join(" ");
    let bits = [
        format!("{to} {from} {rest_words}"),
        format!("<{to}> <{from}> {rest_words}"),
    ];
    let contest = bits.iter().find_map(|text| {
        let bits = pack(text).ok()?;
        match (bits & 0b111, bits >> 3 & 0b111) {
            (0, 3 | 4) => Some(Contest::FieldDay),
            (3, _) => Some(Contest::Roundup),
            (5, _) => Some(Contest::EuVhf),
            _ => None,
        }
    })?;
    Some((contest, rest.first() == Some(&"R")))
}

/// The first text that has a form of its own and comes back as it is.
fn fits(tries: &[String]) -> Option<String> {
    tries.iter().map(|text| text.trim()).find_map(|text| {
        let bits = pack(text).ok()?;
        // Free text would carry it as well, but no program reads calls there.
        let free = bits & 0b111 == 0 && bits >> 3 & 0b111 == 0;
        let mut calls = CallBook::default();
        super::message::calls_in(text).for_each(|call| calls.hear(call));
        text.split_whitespace()
            .for_each(|word| calls.hear(word.trim_matches(['<', '>'])));
        (!free && unpack(bits, &calls)? == text).then(|| text.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_goes_from_cq_to_73() {
        let one = Station::new("k1abc", "FN31pr").unwrap();
        let other = Station::new("K1ABD", "FN42").unwrap();
        let mut heard = one.cq().unwrap();
        assert_eq!(heard, "CQ K1ABC FN31");
        for (from, expected) in [
            (&other, "K1ABC K1ABD FN42"),
            (&one, "K1ABD K1ABC -07"),
            (&other, "K1ABC K1ABD R-07"),
            (&one, "K1ABD K1ABC RR73"),
            (&other, "K1ABC K1ABD 73"),
        ] {
            heard = from.reply(&heard, -7.4).unwrap().text;
            assert_eq!(heard, expected);
        }
        assert!(one.reply(&heard, 0.0).unwrap_err().contains("complete"));
    }

    #[test]
    fn a_contact_in_jt65_ends_with_rrr_and_has_reports_below_zero() {
        let one = Station::new("k1abc", "FN31pr").unwrap().slow();
        let other = Station::new("K1ABD", "FN42").unwrap();
        let other = other.in_contest(Some(Contest::Grid), "").slow();
        let mut heard = one.cq().unwrap();
        assert_eq!(heard, "CQ K1ABC FN31");
        for (from, expected) in [
            (&other, "K1ABC K1ABD FN42"),
            (&one, "K1ABD K1ABC -01"),
            (&other, "K1ABC K1ABD R-01"),
            (&one, "K1ABD K1ABC RRR"),
            (&other, "K1ABC K1ABD 73"),
        ] {
            heard = from.reply(&heard, 4.0).unwrap().text;
            assert_eq!(heard, expected);
        }
        // What no program can read as calls is not offered.
        let far = Station::new("PJ4/K1ABC", "FK52").unwrap().slow();
        assert!(far.reply("CQ K1ABD FN42", -9.0).is_err());
    }

    #[test]
    fn reports_stay_in_range_and_long_calls_go_as_they_fit() {
        let me = Station::new("K1ABC", "").unwrap();
        assert_eq!(me.cq().unwrap(), "CQ K1ABC");
        assert_eq!(
            me.reply("K1ABC K1ABD FN42", 60.0).unwrap().text,
            "K1ABD K1ABC +49"
        );
        assert_eq!(
            me.reply("K1ABC K1ABD", -44.0).unwrap().text,
            "K1ABD K1ABC -30"
        );
        assert_eq!(
            me.reply("CQ POTA K1ABD FN42", 0.0).unwrap().text,
            "K1ABD K1ABC"
        );

        let far = Station::new("PJ4/K1ABC", "FK52").unwrap();
        assert_eq!(far.cq().unwrap(), "CQ PJ4/K1ABC");
        let mut heard = far.cq().unwrap();
        let near = Station::new("K1ABD", "FN42").unwrap();
        let mut said = Vec::new();
        for from in [&near, &far, &near, &far, &near] {
            let reply = from.reply(&heard, -3.0).unwrap();
            assert!(pack(&reply.text).is_ok());
            heard = reply.text;
            said.push(heard.clone());
        }
        assert!(
            said[1].ends_with("-03") && said[2].ends_with("R-03"),
            "{said:?}"
        );
        assert!(
            said[3].ends_with("RR73") && said[4].ends_with("73"),
            "{said:?}"
        );
        assert!(said
            .iter()
            .all(|s| s.contains("PJ4/K1ABC") && s.contains("K1ABD")));
    }

    #[test]
    fn what_has_no_usual_answer_gets_none() {
        let me = Station::new("K1ABC", "FN31").unwrap();
        for (heard, why) in [
            ("K1ABD N0CALL -10", "not for K1ABC"),
            ("CQ FD K1ABD FN42", "set your exchange"),
            ("CQ RU K1ABD FN42", "set your exchange"),
            ("K1ABC RR73; K1ABD <N0CALL> -08", "complete"),
            ("K1ABD RR73; K1ABD <N0CALL> -08", "not for K1ABC"),
            ("K1ABC <...> -10", "in full"),
            ("K1ABC K1ABD HELLO", "write the answer"),
            ("K1ABC K1ABD 17B EMA", "set your exchange"),
            ("HELLO", "between two"),
            ("CQ", "no callsign"),
            ("", "between two"),
        ] {
            let got = me.reply(heard, 0.0).unwrap_err();
            assert!(got.contains(why), "{heard}: {got}");
        }
        assert!(Station::new(" ", "").unwrap_err().contains("set your"));
        assert!(Station::new("HELLO", "").is_err());
    }

    /// Two stations in turn, from the CQ of the first to its last word.
    fn contact(one: &Station, other: &Station) -> Vec<String> {
        let mut said = vec![one.cq().unwrap()];
        for from in [other, one, other, one, other] {
            match from.reply(said.last().unwrap(), -4.0) {
                Ok(reply) => said.push(reply.text),
                Err(_) => break,
            }
        }
        said
    }

    #[test]
    fn a_contest_contact_uses_the_form_of_the_contest() {
        let one = Station::new("K1ABC", "FN31").unwrap();
        let other = Station::new("K1ABD", "FN42").unwrap();
        for (contest, mine, theirs, expected) in [
            (
                Contest::Grid,
                "",
                "",
                [
                    "CQ TEST K1ABC FN31",
                    "K1ABC K1ABD FN42",
                    "K1ABD K1ABC R FN31",
                    "K1ABC K1ABD RR73",
                ],
            ),
            (
                Contest::FieldDay,
                "2a ct",
                "17B EMA",
                [
                    "CQ FD K1ABC FN31",
                    "K1ABC K1ABD 17B EMA",
                    "K1ABD K1ABC R 2A CT",
                    "K1ABC K1ABD RR73",
                ],
            ),
            (
                Contest::Roundup,
                "CT",
                "0012",
                [
                    "CQ RU K1ABC FN31",
                    "K1ABC K1ABD 579 0012",
                    "K1ABD K1ABC R 579 CT",
                    "K1ABC K1ABD RR73",
                ],
            ),
        ] {
            let one = one.clone().in_contest(Some(contest), mine);
            // The one that answers follows the CQ, whatever is set there.
            let said = contact(&one, &other.clone().in_contest(None, theirs));
            assert_eq!(said[..4], expected, "{contest:?}");
        }
    }

    #[test]
    fn european_vhf_has_numbers_after_both_grids() {
        let one = Station::new("K1ABC", "FN31PR").unwrap();
        let other = Station::new("K1ABD", "FN42aa").unwrap();
        let one = one.in_contest(Some(Contest::EuVhf), "007 FN31PR");
        let other = other.in_contest(Some(Contest::EuVhf), "12");
        let said = contact(&one, &other);
        let expected = [
            "CQ TEST K1ABC FN31",
            "K1ABC K1ABD FN42",
            "<K1ABD> <K1ABC> 570007 FN31PR",
            "<K1ABC> <K1ABD> R 570012 FN42AA",
            "K1ABD K1ABC RR73",
        ];
        assert_eq!(said[..5], expected);
        for (grid, own, why) in [
            ("FN31", "7", "six"),
            ("FN31PR", "", "serial"),
            ("FN31PR", "2048", "serial"),
        ] {
            let me = Station::new("K1ABC", grid).unwrap();
            let got = me.in_contest(Some(Contest::EuVhf), own);
            let got = got.reply("K1ABC K1ABD FN42", 0.0).unwrap_err();
            assert!(got.contains(why), "{got}");
        }
    }

    #[test]
    fn a_contest_exchange_that_has_no_form_is_refused() {
        let me = Station::new("K1ABC", "").unwrap();
        for (contest, own, why) in [
            (Contest::Grid, "", "your grid"),
            (Contest::FieldDay, "2A NOWHERE", "not an exchange"),
            (Contest::Roundup, "CONNECTICUT", "not an exchange"),
        ] {
            let got = me.clone().in_contest(Some(contest), own);
            let got = got.reply("CQ K1ABD FN42", 0.0).unwrap_err();
            assert!(got.contains(why), "{contest:?}: {got}");
        }
        let thanks = me.in_contest(None, "CT");
        let reply = thanks.reply("TU; K1ABC K1ABD 559 0007", 20.0).unwrap();
        assert_eq!(reply.text, "K1ABD K1ABC R 599 CT");
    }

    #[test]
    fn the_second_call_of_an_expedition_message_gets_its_answer() {
        let me = Station::new("K1ABD", "FN42").unwrap();
        let reply = me.reply("K1ABC RR73; K1ABD <PJ4/N0CALL> -08", -12.0);
        let reply = reply.unwrap();
        assert_eq!(reply.to, "PJ4/N0CALL");
        assert_eq!(reply.text, "<PJ4/N0CALL> K1ABD R-12");
    }
}
