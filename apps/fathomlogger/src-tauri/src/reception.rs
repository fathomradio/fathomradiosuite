//! The last 24 hours of reception reports from PSK Reporter, when the
//! operator asks for them. Written from its "PSK Reporter: Developer
//! Information" page.
//!
//! What comes back is kept as heard stations, never as contacts. The question
//! names one callsign, and nothing else about the operator is sent.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use fathomlogger_core::{Callsign, Grid, Heard, Mode};
use serde::{Deserialize, Serialize};
use ureq::Agent;

use crate::desk::Desk;
use crate::services::{agent, read_up_to};

const QUERY: &str = "https://retrieve.pskreporter.info/query";
const SOURCE: &str = "PSK Reporter";
const DAY_S: i64 = 86_400;
/// It asks to be asked no more often than this.
const EVERY_MS: i64 = 300_000;
const LARGEST: u64 = 8 << 20;
const LONGEST: Duration = Duration::from_secs(45);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// Stations that `call` heard.
    By,
    /// Stations that heard `call`.
    Of,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    pub reports: usize,
    /// When the oldest was heard, or 0. In December 2026 it gave one hour,
    /// whatever was asked for, so the window tells how far back this goes.
    pub oldest_ms: i64,
}

/// What receivers in one grid square heard in the last minutes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Around {
    pub grid: String,
    pub at_ms: i64,
    /// Each station once on a band and mode.
    pub stations: Vec<AroundStation>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct AroundStation {
    pub band: String,
    pub mode: String,
    pub call: String,
}

/// Seconds that count as now for [`Around`].
const AROUND_S: i64 = 900;

/// When each question was last asked, and the last answer about a square.
#[derive(Default)]
pub struct Reception(
    Mutex<HashMap<(Side, String), i64>>,
    Mutex<HashMap<String, (i64, Option<Around>)>>,
);

impl Reception {
    pub fn fetch(&self, desk: &Desk, call: &str, side: Side) -> Result<Fetched, String> {
        self.fetch_from(agent(), QUERY, desk, call, side, crate::desk::now_ms())
    }

    /// What is heard in the square of `grid`. The square is all that is told.
    /// The last answer is given again while it is too soon for another question.
    pub fn around(&self, grid: &str) -> Result<Around, String> {
        self.around_from(agent(), QUERY, grid, crate::desk::now_ms())
    }

    fn around_from(
        &self,
        agent: &Agent,
        at: &str,
        grid: &str,
        now_ms: i64,
    ) -> Result<Around, String> {
        let grid = Grid::parse(grid.trim()).map_err(|e| e.to_string())?;
        let square = grid
            .as_str()
            .get(..4)
            .ok_or("a grid square of four signs is needed")?
            .to_ascii_uppercase();
        {
            let mut asked = self.1.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((last, kept)) = asked.get(&square) {
                if now_ms - last < EVERY_MS {
                    return kept.clone().ok_or_else(|| {
                        format!("{SOURCE} gave no answer. It is asked again in five minutes")
                    });
                }
            }
            asked.insert(square.clone(), (now_ms, None));
        }
        let sent = agent
            .get(at)
            .query("receiverCallsign", &square)
            .query("modify", "grid")
            .query("flowStartSeconds", format!("-{AROUND_S}"))
            .query("rronly", "1")
            .query("noactive", "1")
            .config()
            .timeout_global(Some(LONGEST))
            .build()
            .call();
        let mut stations: Vec<_> = answered(sent, now_ms)?
            .iter()
            .filter(|h| h.last_ms >= now_ms - AROUND_S * 1_000 - EVERY_MS)
            .filter_map(|h| {
                let at = heard_where(h).filter(|at| at.grid.starts_with(&square))?;
                Some(AroundStation {
                    band: Some(at.band).filter(|b| !b.is_empty())?,
                    mode: at.mode,
                    call: h.call.as_str().to_string(),
                })
            })
            .collect();
        stations.sort();
        stations.dedup();
        let found = Around {
            grid: square.clone(),
            at_ms: now_ms,
            stations,
        };
        let mut asked = self.1.lock().unwrap_or_else(|p| p.into_inner());
        asked.insert(square, (now_ms, Some(found.clone())));
        Ok(found)
    }

    fn fetch_from(
        &self,
        agent: &Agent,
        at: &str,
        desk: &Desk,
        call: &str,
        side: Side,
        now_ms: i64,
    ) -> Result<Fetched, String> {
        let call = Callsign::parse(call.trim())
            .map_err(|e| e.to_string())?
            .as_str()
            .to_ascii_uppercase();
        {
            let mut asked = self.0.lock().unwrap_or_else(|p| p.into_inner());
            let last = asked.get(&(side, call.clone())).copied();
            if let Some(wait) = last.map(|t| t + EVERY_MS - now_ms).filter(|w| *w > 0) {
                return Err(format!(
                    "{SOURCE} asks for five minutes between questions. Try again in {} s",
                    (wait + 999) / 1_000
                ));
            }
            asked.insert((side, call.clone()), now_ms);
        }
        let name = match side {
            Side::By => "receiverCallsign",
            Side::Of => "senderCallsign",
        };
        let sent = agent
            .get(at)
            .query(name, &call)
            .query("flowStartSeconds", format!("-{DAY_S}"))
            .query("rronly", "1")
            .query("noactive", "1")
            .query("nolocator", "1")
            .config()
            .timeout_global(Some(LONGEST))
            .build()
            .call();
        let found = answered(sent, now_ms)?;
        let mut heard: Vec<Heard> = found
            .into_iter()
            // It matches the call as it likes. Only the one asked for counts.
            .filter(|h| match side {
                Side::By => h.reporter == call,
                Side::Of => h.call.as_str().eq_ignore_ascii_case(&call),
            })
            .collect();
        heard.sort_by_key(|h| h.last_ms);
        let reports = heard.len();
        let oldest_ms = heard.first().map_or(0, |h| h.last_ms);
        if side == Side::Of {
            desk.keep_signals(&heard, now_ms)?;
        }
        desk.keep_heard(heard, Vec::new())?;
        Ok(Fetched { reports, oldest_ms })
    }
}

fn answered(
    sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    now_ms: i64,
) -> Result<Vec<Heard>, String> {
    let answer = read_up_to(sent, LARGEST).map_err(|why| format!("{SOURCE} {why}"))?;
    match answer.status {
        200 => read(&answer.text, now_ms),
        429 | 503 => Err(format!("{SOURCE} takes no more questions for now")),
        code => Err(format!("{SOURCE} answered with code {code}")),
    }
}

/// The reports in an answer that can be read. An answer that broke off is
/// refused whole.
fn read(text: &str, now_ms: i64) -> Result<Vec<Heard>, String> {
    if !text.contains("<receptionReports") {
        return Err(format!("{SOURCE} gave an answer this app does not know"));
    }
    let whole = text.trim_end().ends_with("</receptionReports>")
        || (!text.contains("<receptionReport ") && text.trim_end().ends_with("/>"));
    if !whole {
        return Err(format!("the answer from {SOURCE} broke off"));
    }
    Ok(text
        .split("<receptionReport ")
        .skip(1)
        .filter_map(|rest| report(&attributes(&rest[..rest.find('>')?]), now_ms))
        .collect())
}

fn report(has: &HashMap<String, String>, now_ms: i64) -> Option<Heard> {
    let get = |name: &str| has.get(name).map_or("", String::as_str);
    let call = Callsign::parse(&get("sendercallsign").to_ascii_uppercase()).ok()?;
    let reporter = get("receivercallsign").to_ascii_uppercase();
    let at = get("flowstartseconds").parse::<i64>().ok()? * 1_000;
    // A day, with a little room for a wrong clock.
    if reporter.is_empty() || at > now_ms + EVERY_MS || at < now_ms - (DAY_S + 3_600) * 1_000 {
        return None;
    }
    let freq_hz = get("frequency").parse::<u64>().ok().filter(|f| *f > 0)?;
    let mode = Some(get("mode")).filter(|m| !m.is_empty());
    let grid = |name: &str| Grid::parse(get(name)).ok().map(|g| g.as_str().to_string());
    let mut comment = Vec::new();
    if let Ok(db) = get("snr").parse::<i32>() {
        comment.push(format!("{db} dB"));
    }
    if let Some(grid) = grid("senderlocator") {
        comment.push(format!("from {grid}"));
    }
    if let Some(grid) = grid("receiverlocator") {
        comment.push(format!("heard in {grid}"));
    }
    Some(Heard {
        source: SOURCE.into(),
        reporter,
        call,
        freq_hz,
        mode: mode.map(Mode::parse),
        comment: comment.join(", "),
        first_ms: at,
        last_ms: at,
    })
}

/// Who heard the operator, and where.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeardWhere {
    pub reporter: String,
    pub grid: String,
    pub db: Option<i32>,
    pub freq_hz: u64,
    pub band: String,
    pub mode: String,
    pub at_ms: i64,
}

/// The signal in decibels that [`report`] wrote.
pub fn strength(comment: &str) -> Option<i32> {
    let mut parts = comment.split(", ");
    parts.find_map(|p| p.strip_suffix(" dB")?.parse().ok())
}

/// Read back from what [`report`] wrote. A report from another source has no
/// place, and one without a place is no use on a map.
pub fn heard_where(heard: &Heard) -> Option<HeardWhere> {
    if heard.source != SOURCE {
        return None;
    }
    let mut parts = heard.comment.split(", ");
    let grid = parts.find_map(|p| p.strip_prefix("heard in "))?;
    Some(HeardWhere {
        reporter: heard.reporter.clone(),
        grid: Grid::parse(grid).ok()?.as_str().to_string(),
        db: strength(&heard.comment),
        freq_hz: heard.freq_hz,
        band: heard
            .band()
            .map_or_else(String::new, |b| b.as_adif().into()),
        mode: heard
            .mode
            .as_ref()
            .map_or_else(String::new, |m| m.as_adif().into()),
        at_ms: heard.last_ms,
    })
}

/// `name="value"` pairs, by name in lower case. The page also shows values
/// without quotes.
fn attributes(tag: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = tag;
    while let Some((name, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let (value, next) = match after.chars().next() {
            Some(quote @ ('"' | '\'')) => match after[1..].split_once(quote) {
                Some(both) => both,
                None => break,
            },
            _ => after.split_once(char::is_whitespace).unwrap_or((after, "")),
        };
        let plain: String = value.chars().filter(|c| !c.is_control()).take(40).collect();
        let plain = plain.trim_end_matches('/').trim().to_string();
        out.insert(name.trim().to_ascii_lowercase(), plain);
        rest = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    const NOW: i64 = 1_797_600_000_000;

    fn answer() -> String {
        let at = NOW / 1_000;
        format!(
            r#"<?xml version="1.0"?>
<receptionReports currentSeconds="{at}">
 <lastSequenceNumber value="7"/>
 <receptionReport receiverCallsign="N0CALL" receiverLocator="FN31pr" senderCallsign="K1ABC" senderLocator="FN42" frequency="14075210" flowStartSeconds="{}" mode="FT8" isSender="1" sNR="-12" />
 <receptionReport receiverCallsign="N0CALL" receiverLocator="FN31" senderCallsign="K1ABC" frequency=14075211 flowStartSeconds={} mode="FT8" />
 <receptionReport receiverCallsign="N0CALL/P" senderCallsign="K1ABD" frequency="7074500" flowStartSeconds="{at}" mode="FT8"/>
 <receptionReport receiverCallsign="N0CALL" senderCallsign="K1ABD" flowStartSeconds="{at}" mode="FT8"/>
 <receptionReport receiverCallsign="N0CALL" senderCallsign="W1AMXY" frequency="7074500" flowStartSeconds="{}" mode="FT8"/>
</receptionReports>
"#,
            at - 400,
            at - 100,
            at - 200_000
        )
    }

    #[test]
    fn reports_are_read_and_a_broken_answer_is_not() {
        let found = read(&answer(), NOW).unwrap();
        // One has no frequency, and one is older than was asked for.
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].comment, "-12 dB, from FN42, heard in FN31PR");
        assert_eq!(
            (found[1].freq_hz, found[1].comment.as_str()),
            (14_075_211, "heard in FN31")
        );
        assert_eq!(found[0].mode, Some(Mode::parse("FT8")));
        let at = heard_where(&found[0]).unwrap();
        assert_eq!(
            (at.grid.as_str(), at.db, at.mode.as_str()),
            ("FN31PR", Some(-12), "FT8")
        );
        assert_eq!(heard_where(&found[1]).unwrap().db, None);
        let elsewhere = Heard {
            source: "cluster".into(),
            ..found[0].clone()
        };
        assert_eq!(heard_where(&elsewhere), None);
        let text = answer();
        assert!(read(&text[..text.len() - 40], NOW)
            .unwrap_err()
            .contains("broke off"));
        assert!(read("<html>busy</html>", NOW).is_err());
        assert_eq!(
            read("<receptionReports currentSeconds=\"1\"/>", NOW),
            Ok(vec![])
        );
        assert_eq!(
            read("<receptionReports></receptionReports>", NOW),
            Ok(vec![])
        );
        for odd in ["", "=", "a=", "a=\"", "a='b", "a=\"b\"c"] {
            attributes(odd);
        }
    }

    #[test]
    fn they_are_kept_as_heard_and_asked_for_only_every_five_minutes() {
        let dir = std::env::temp_dir().join(format!("fathomlogger-psk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/query", server.local_addr().unwrap());
        // The kept rows are judged by the real clock.
        let now = crate::desk::now_ms();
        let text = answer().replace(&(NOW / 1_000).to_string()[..], &(now / 1_000).to_string());
        let text = text
            .replace(
                &(NOW / 1_000 - 400).to_string(),
                &(now / 1_000 - 400).to_string(),
            )
            .replace(
                &(NOW / 1_000 - 100).to_string(),
                &(now / 1_000 - 100).to_string(),
            );
        let thread = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for status in ["200 OK", "429 Too Many Requests"] {
                let (mut to, _) = server.accept().unwrap();
                let mut buf = [0; 2_048];
                let n = to.read(&mut buf).unwrap();
                asked.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let len = text.len();
                write!(
                    to,
                    "HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{text}"
                )
                .unwrap();
            }
            asked
        });
        let psk = Reception::default();
        let agent = crate::services::build(false);
        let ask = |call: &str, side, ms| psk.fetch_from(&agent, &at, &desk, call, side, ms);
        assert!(ask("no call", Side::By, now).is_err());
        let got = ask("n0call", Side::By, now).unwrap();
        assert_eq!(
            got,
            Fetched {
                reports: 2,
                oldest_ms: (now / 1_000 - 400) * 1_000
            }
        );
        // Two reports of one stay are one row, and none is a contact.
        let rows = desk.activity("", "", 9).unwrap();
        assert_eq!(
            (rows.len(), rows[0].call.as_str(), rows[0].contact),
            (1, "K1ABC", None)
        );
        assert_eq!(rows[0].heard_by, "N0CALL · PSK Reporter");
        let who = |call: &str, since| desk.heard_me(call, since).unwrap();
        assert!(who("k1abc", now - 200_000).contains(&("N0CALL".into(), "20M".into())));
        assert!(who("K1ABC", now).is_empty() && who("N0CALL", 0).is_empty());
        assert!(desk.search("", 9).unwrap().is_empty());
        assert!(ask("N0CALL", Side::By, now + 1_000)
            .unwrap_err()
            .contains("299 s"));
        assert!(ask("N0CALL", Side::Of, now)
            .unwrap_err()
            .contains("no more"));
        let asked = thread.join().unwrap();
        assert!(asked[0]
            .starts_with("GET /query?receiverCallsign=N0CALL&flowStartSeconds=-86400&rronly=1"));
        assert!(asked[1].starts_with("GET /query?senderCallsign=N0CALL&"));
        drop(desk);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_is_heard_in_a_square_is_counted_and_not_kept() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/query", server.local_addr().unwrap());
        let row = |call: &str, grid: &str, hz: u32, ago: i64| {
            format!(
                r#"<receptionReport receiverCallsign="N0CALL" receiverLocator="{grid}" senderCallsign="{call}" frequency="{hz}" flowStartSeconds="{}" mode="FT8"/>"#,
                NOW / 1_000 - ago
            )
        };
        let text = format!(
            "<receptionReports>{}</receptionReports>",
            [
                row("K1ABC", "FN31pr", 14_075_000, 60),
                row("K1ABC", "FN31", 14_076_000, 90),
                row("K1ABC", "FN31", 7_075_000, 90),
                row("K1ABD", "FN32", 14_075_000, 60),
                row("W1AMXY", "FN31", 14_075_000, 3_000),
                row("W1AMXT", "FN31", 1, 60),
            ]
            .concat()
        );
        let thread = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for status in ["200 OK", "503 Busy"] {
                let (mut to, _) = server.accept().unwrap();
                let mut buf = [0; 2_048];
                let n = to.read(&mut buf).unwrap();
                asked.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let len = text.len();
                write!(
                    to,
                    "HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{text}"
                )
                .unwrap();
            }
            asked
        });
        let psk = Reception::default();
        let agent = crate::services::build(false);
        let ask = |grid: &str, ms| psk.around_from(&agent, &at, grid, ms);
        assert!(ask("nowhere", NOW).is_err());
        let got = ask("fn31pr", NOW).unwrap();
        let on = |band: &str| AroundStation {
            band: band.into(),
            mode: "FT8".into(),
            call: "K1ABC".into(),
        };
        assert_eq!(got.stations, [on("20M"), on("40M")]);
        // Too soon: the same answer, and nobody is asked.
        assert_eq!(ask("FN31", NOW + 1_000), Ok(got));
        assert!(ask("FN31", NOW + EVERY_MS).unwrap_err().contains("no more"));
        assert!(ask("FN31", NOW + EVERY_MS + 1)
            .unwrap_err()
            .contains("five minutes"));
        let asked = thread.join().unwrap();
        assert!(asked[0].starts_with(
            "GET /query?receiverCallsign=FN31&modify=grid&flowStartSeconds=-900&rronly=1"
        ));
    }
}
