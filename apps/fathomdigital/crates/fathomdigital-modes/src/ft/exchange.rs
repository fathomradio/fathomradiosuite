//! What to say next in an ordinary contact.
//!
//! This only suggests a text. The operator chooses the message it answers and
//! sends each one, so nothing here makes a contact.

use super::message::{pack, unpack, CallBook};

/// Words after CQ that ask for a contest exchange.
const CONTESTS: [&str; 4] = ["TEST", "FD", "RU", "WW"];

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
        let grid: String = grid.trim().to_uppercase().chars().take(4).collect();
        let station = Self {
            call,
            grid: (grid.len() == 4).then_some(grid),
        };
        station.cq()?;
        Ok(station)
    }

    /// A call to anyone.
    ///
    /// # Errors
    ///
    /// The call cannot be sent.
    pub fn cq(&self) -> Result<String, String> {
        let grid = self.grid.as_deref().unwrap_or("");
        fits(&[
            format!("CQ {} {grid}", self.call),
            format!("CQ {}", self.call),
        ])
        .ok_or_else(|| format!("{} is not a callsign these modes can send", self.call))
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
        let report = format!("{:+03.0}", snr_db.round().clamp(-30.0, 49.0));
        if words.first() == Some(&"CQ") {
            // CQ, perhaps a word for whom it is, the call, perhaps a grid.
            let call = |word: &&str| {
                let word = plain(word);
                word.len() > 2
                    && word.bytes().any(|b| b.is_ascii_digit())
                    && word.bytes().any(|b| b.is_ascii_uppercase())
            };
            if words.get(1).is_some_and(|word| CONTESTS.contains(word)) {
                return Err("this station wants a contest exchange, so write the answer".into());
            }
            let first = words[1..].iter().find(|word| call(word));
            let to = plain(first.ok_or("this CQ has no callsign")?);
            let grid = self.grid.as_deref().unwrap_or("");
            return self.answer(to, &[grid, ""]);
        }
        let [us, to, rest @ ..] = words.as_slice() else {
            return Err("this is no message between two stations".into());
        };
        if plain(us) != self.call {
            return Err(format!("this message is not for {}", self.call));
        }
        let number = |word: &str| {
            let digits = word.strip_prefix(['+', '-']);
            digits.is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        };
        let next = match rest {
            [] => report,
            ["RR73" | "RRR"] => "73".into(),
            ["73"] => return Err("this contact is complete".into()),
            [word] if number(word) => format!("R{report}"),
            [word] if word.strip_prefix('R').is_some_and(number) => "RR73".into(),
            [grid] if grid.len() == 4 => report,
            _ => return Err("this is no ordinary message, so write the answer".into()),
        };
        self.answer(plain(to), &[&next])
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
                ]
            })
            .collect();
        match fits(&tries) {
            Some(text) => Ok(Reply { to, text }),
            None => Err(format!("{to} and {me} do not fit in one message")),
        }
    }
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
            ("CQ TEST K1ABD FN42", "contest"),
            ("K1ABC <...> -10", "in full"),
            ("K1ABC K1ABD R 17B EMA", "write the answer"),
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
}
