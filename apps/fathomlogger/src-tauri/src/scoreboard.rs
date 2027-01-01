//! The live score on the Contest Online ScoreBoard, when the operator turns
//! that on for a contest. Written from its "Online scoring XML specification"
//! page as it was in December 2026.
//!
//! Only totals go out, never a contact. The name, email and post address that
//! a Cabrillo file may have stay here, and the grid is cut to four signs. The
//! password is kept in the system's password store and never shown.

use std::time::Duration;

use base64::Engine as _;
use fathomlogger_core::BoardRow;
use serde::Serialize;
use ureq::Agent;

use crate::services::{agent, read_up_to, said, Answer};
use crate::uploads::{forget_secret, read_secret, save_secret};

const GATEWAY: &str = "https://contestonlinescore.com/post/";
const SECRET: &str = "contest scoreboard";
const LONGEST: Duration = Duration::from_secs(20);

/// What the scoreboard is told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The contest's name on the scoreboard.
    pub contest: String,
    pub call: String,
    pub operators: Vec<String>,
    pub power: String,
    pub assisted: bool,
    /// `ONE`, `TWO` or `UNLIMITED`.
    pub transmitter: &'static str,
    pub multi: bool,
    /// `ALL`, or a band as Cabrillo has it.
    pub bands: String,
    pub mode: String,
    pub overlay: String,
    pub club: String,
    pub country: String,
    pub cq_zone: Option<u16>,
    pub itu_zone: Option<u16>,
    pub section: String,
    pub state: String,
    pub grid: String,
    pub rows: Vec<BoardRow>,
    /// Below zero in a contest that counts that way.
    pub score: i64,
    /// UTC, such as `2026-12-26 17:30:00`.
    pub at: String,
}

/// How a posting went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Posted {
    pub ok: bool,
    pub said: String,
    /// Asking again would bring the same answer, so posting should end.
    pub stop: bool,
}

pub fn set_password(password: Option<&str>) -> Result<(), String> {
    let Some(password) = password else {
        return forget_secret(SECRET);
    };
    if password.is_empty() || password.len() > 200 || password.contains(char::is_control) {
        return Err("that is not a password".into());
    }
    save_secret(SECRET, password)
}

pub fn post(user: &str, report: &Report) -> Posted {
    let password = match read_secret(SECRET) {
        Ok(password) => password,
        Err(why) => return refused(format!("The password cannot be read: {why}")),
    };
    post_to(agent(), GATEWAY, user, &password, report)
}

fn refused(said: String) -> Posted {
    Posted {
        ok: false,
        said,
        stop: true,
    }
}

fn post_to(agent: &Agent, at: &str, user: &str, password: &str, report: &Report) -> Posted {
    let login = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
    let sent = agent
        .post(at)
        .header("Authorization", format!("Basic {login}"))
        .content_type("text/xml; charset=utf-8")
        .config()
        .timeout_global(Some(LONGEST))
        .build()
        .send(xml(report));
    match read_up_to(sent, 100_000) {
        Ok(answer) => heard(&answer),
        // The network may come back.
        Err(why) => Posted {
            ok: false,
            said: format!("The scoreboard {why}"),
            stop: false,
        },
    }
}

/// The page says that it answers `{"status":200,"status_message":"OK-Full"}`,
/// or another status with its reason.
fn heard(answer: &Answer) -> Posted {
    let told: Option<serde_json::Value> = serde_json::from_str(answer.text.trim()).ok();
    let status = told.as_ref().and_then(|t| t["status"].as_u64());
    let words = told
        .as_ref()
        .and_then(|t| t["status_message"].as_str())
        .map(said)
        .unwrap_or_default();
    match (answer.status, status) {
        (200, Some(200)) => Posted {
            ok: true,
            said: "The scoreboard took the score".into(),
            stop: false,
        },
        (401 | 403, _) | (_, Some(401 | 403)) => {
            refused("The scoreboard does not know this call and password".into())
        }
        (_, Some(code)) if (400..500).contains(&code) => {
            refused(format!("The scoreboard refused the score: {words}"))
        }
        (code, _) => Posted {
            ok: false,
            said: format!("The scoreboard gave an answer this app does not know, with code {code}"),
            stop: false,
        },
    }
}

fn xml(r: &Report) -> String {
    let mut out = String::from("<?xml version=\"1.0\"?>\n<dynamicresults>\n");
    line(&mut out, "contest", &r.contest);
    line(&mut out, "call", &r.call);
    line(&mut out, "ops", &operators(&r.operators, &r.call));
    out.push_str(&format!(
        "<class power=\"{}\" assisted=\"{}\" transmitter=\"{}\" ops=\"{}\" bands=\"{}\" mode=\"{}\" overlay=\"{}\"></class>\n",
        escaped(&r.power),
        if r.assisted { "ASSISTED" } else { "NON-ASSISTED" },
        r.transmitter,
        if r.multi { "MULTI-OP" } else { "SINGLE-OP" },
        escaped(&r.bands),
        escaped(&r.mode),
        escaped(&r.overlay),
    ));
    let zone = |zone: Option<u16>| zone.map(|z| z.to_string()).unwrap_or_default();
    line(&mut out, "club", &r.club);
    line(&mut out, "soft", "FathomLogger");
    line(&mut out, "version", env!("CARGO_PKG_VERSION"));
    out.push_str("<qth>\n");
    line(&mut out, "dxcccountry", &r.country);
    line(&mut out, "cqzone", &zone(r.cq_zone));
    line(&mut out, "iaruzone", &zone(r.itu_zone));
    line(&mut out, "arrlsection", &r.section);
    line(&mut out, "stprvoth", &r.state);
    line(&mut out, "grid4", &r.grid);
    out.push_str("</qth>\n<breakdown>\n");
    let mut total = BoardRow::default();
    let sign = if r.score < 0 { "-" } else { "" };
    for row in &r.rows {
        // Contacts without a band are in the total alone.
        if !row.band.is_empty() {
            push_row(&mut out, board_band(row.band), row.mode, row, sign);
        }
        total.qsos += row.qsos;
        total.points += row.points;
        for (kind, count) in &row.multipliers {
            *total.multipliers.entry(kind).or_insert(0) += count;
        }
    }
    push_row(&mut out, "total", "ALL", &total, sign);
    out.push_str(&format!(
        "</breakdown>\n<score>{}</score>\n<timestamp>{}</timestamp>\n</dynamicresults>\n",
        r.score, r.at
    ));
    out
}

/// A line for a value that is known.
fn line(out: &mut String, name: &str, value: &str) {
    if !value.is_empty() {
        out.push_str(&format!("<{name}>{}</{name}>\n", escaped(value)));
    }
}

fn push_row(out: &mut String, band: &str, mode: &str, row: &BoardRow, sign: &str) {
    let place = format!("band=\"{band}\" mode=\"{mode}\"");
    out.push_str(&format!("<qso {place}>{}</qso>\n", row.qsos));
    for (kind, count) in &row.multipliers {
        out.push_str(&format!("<mult {place} type=\"{kind}\">{count}</mult>\n"));
    }
    out.push_str(&format!("<point {place}>{sign}{}</point>\n", row.points));
}

/// `20M` is `20` in the examples. The bands below 2 m have no example.
fn board_band(adif: &str) -> &str {
    let meters = adif.strip_suffix('M').unwrap_or(adif);
    if meters.ends_with(|c: char| c.is_ascii_digit()) {
        meters
    } else {
        adif
    }
}

/// The calls with commas between them, up to the 250 signs it takes.
fn operators(all: &[String], call: &str) -> String {
    let mut out = String::new();
    for one in all {
        if out.len() + one.len() + 2 > 250 {
            break;
        }
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(one);
    }
    if out.is_empty() {
        out.push_str(call);
    }
    out
}

fn escaped(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c => c.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn report() -> Report {
        let row = |band, mode, qsos, points, zones| BoardRow {
            band,
            mode,
            qsos,
            points,
            multipliers: [("zone", zones)].into(),
        };
        Report {
            contest: "CQ-WW-CW".into(),
            call: "N0CALL".into(),
            power: "LOW".into(),
            transmitter: "ONE",
            bands: "ALL".into(),
            mode: "CW".into(),
            overlay: "N/A".into(),
            club: "Fictional <Club> & Friends".into(),
            country: "K".into(),
            cq_zone: Some(5),
            itu_zone: Some(8),
            grid: "FN31".into(),
            rows: vec![row("20M", "CW", 3, 7, 2), row("40M", "CW", 1, 3, 1)],
            score: 30,
            at: "2026-11-28 01:02:03".into(),
            ..Report::default()
        }
    }

    #[test]
    fn a_score_below_zero_has_its_sign_on_every_band() {
        let text = xml(&Report {
            score: -30,
            ..report()
        });
        assert!(text.contains("<score>-30</score>"));
        assert!(text.contains("<point band=\"20\" mode=\"CW\">-7</point>"));
        assert!(text.contains("<point band=\"total\" mode=\"ALL\">-10</point>"));
    }

    #[test]
    fn a_report_has_what_the_page_asks_for() {
        assert_eq!(
            xml(&report()),
            format!(
                "<?xml version=\"1.0\"?>\n<dynamicresults>\n<contest>CQ-WW-CW</contest>\n\
                 <call>N0CALL</call>\n<ops>N0CALL</ops>\n\
                 <class power=\"LOW\" assisted=\"NON-ASSISTED\" transmitter=\"ONE\" ops=\"SINGLE-OP\" \
                 bands=\"ALL\" mode=\"CW\" overlay=\"N/A\"></class>\n\
                 <club>Fictional &lt;Club&gt; &amp; Friends</club>\n<soft>FathomLogger</soft>\n\
                 <version>{}</version>\n<qth>\n<dxcccountry>K</dxcccountry>\n<cqzone>5</cqzone>\n\
                 <iaruzone>8</iaruzone>\n<grid4>FN31</grid4>\n</qth>\n<breakdown>\n\
                 <qso band=\"20\" mode=\"CW\">3</qso>\n<mult band=\"20\" mode=\"CW\" type=\"zone\">2</mult>\n\
                 <point band=\"20\" mode=\"CW\">7</point>\n<qso band=\"40\" mode=\"CW\">1</qso>\n\
                 <mult band=\"40\" mode=\"CW\" type=\"zone\">1</mult>\n<point band=\"40\" mode=\"CW\">3</point>\n\
                 <qso band=\"total\" mode=\"ALL\">4</qso>\n<mult band=\"total\" mode=\"ALL\" type=\"zone\">3</mult>\n\
                 <point band=\"total\" mode=\"ALL\">10</point>\n</breakdown>\n<score>30</score>\n\
                 <timestamp>2026-11-28 01:02:03</timestamp>\n</dynamicresults>\n",
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[test]
    fn operators_are_calls_with_commas() {
        let all = ["K1ABC", "K1ABD"].map(String::from);
        assert_eq!(operators(&all, "N0CALL"), "K1ABC, K1ABD");
        let many = vec!["K1ABC".to_string(); 90];
        assert!(operators(&many, "N0CALL").len() <= 250);
        assert_eq!((board_band("20M"), board_band("70CM")), ("20", "70CM"));
    }

    fn answered(status: u16, text: &str) -> Posted {
        heard(&Answer {
            status,
            text: text.into(),
        })
    }

    #[test]
    fn a_refusal_ends_it_and_a_fault_does_not() {
        assert!(answered(200, r#"{"status":200,"status_message":"OK-Full"}"#).ok);
        let closed =
            r#"{"status":404,"status_message":"Error! Contest is closed or is not valid"}"#;
        let closed = answered(200, closed);
        assert!(closed.stop && closed.said.ends_with("Contest is closed or is not valid"));
        assert!(answered(401, "").stop);
        let fault = answered(502, "<html>");
        assert!(!fault.ok && !fault.stop);
        assert!(!answered(200, "<html>").ok);
    }

    #[test]
    fn it_goes_out_with_the_call_and_password() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}/post/", server.local_addr().unwrap());
        let taken = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let (mut got, mut part) = (Vec::new(), [0u8; 4096]);
            while !got.windows(17).any(|w| w == b"</dynamicresults>") {
                let n = stream.read(&mut part).unwrap();
                assert!(n > 0, "it broke off");
                got.extend_from_slice(&part[..n]);
            }
            let body = r#"{"status":200,"status_message":"OK-Full"}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            String::from_utf8(got).unwrap()
        });
        let agent = crate::services::build(false);
        let done = post_to(&agent, &at, "N0CALL", "secret", &report());
        assert!(done.ok, "{}", done.said);
        let got = taken.join().unwrap();
        assert!(got.starts_with("POST /post/ HTTP/1.1\r\n"));
        // "N0CALL:secret"
        assert!(got.contains("Basic TjBDQUxMOnNlY3JldA=="), "{got}");
    }
}
