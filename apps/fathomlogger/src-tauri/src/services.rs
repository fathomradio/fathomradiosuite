//! Sending contacts to QRZ Logbook, Club Log, eQSL and HRDLOG.net.
//!
//! Written from what each service publishes: QRZ's Logbook API guide, Club
//! Log's REST API articles, eQSL's real-time interface text and HRDLOG.net's
//! specification. Every address is https, certificates are checked against the
//! computer's own list, and no redirect is followed, so a password goes to the
//! service it is for and nowhere else.
//!
//! A wrong password stops the sending at once. Club Log blocks addresses that
//! keep repeating a refused request.

use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

use fathomlogger_adif::AdifFile;
use fathomlogger_core::{AdifField, SyncTarget};
use serde_json::{json, Value};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::Agent;

use crate::uploads::{Contact, Outcome};

const LONGEST: Duration = Duration::from_secs(30);
/// The most of an answer that is read.
const MAX_ANSWER: u64 = 1_000_000;
/// The most of a service's own words that is shown.
const MAX_SAID: usize = 200;

/// Who a service knows the operator as.
pub struct Login<'a> {
    pub call: &'a str,
    /// The API key, token, password or upload code.
    pub secret: &'a str,
    /// The QTH nickname of an eQSL account, when there are several.
    pub nickname: &'a str,
}

/// How many contacts go in one request.
pub fn batch(target: SyncTarget) -> usize {
    match target {
        SyncTarget::ClubLog => 100,
        _ => 1,
    }
}

/// How many contacts one press of Send now sends.
pub fn most(target: SyncTarget) -> usize {
    match target {
        SyncTarget::ClubLog => 5_000,
        _ => 500,
    }
}

fn address(target: SyncTarget) -> &'static str {
    match target {
        SyncTarget::Qrz => "https://logbook.qrz.com/api",
        SyncTarget::ClubLog => "https://clublog.org/api/v1",
        SyncTarget::Eqsl => "https://www.eqsl.cc/qslcard/ImportADIF.cfm",
        SyncTarget::Hrdlog => "https://robot.hrdlog.net/NewEntry.aspx",
        _ => "",
    }
}

/// Send `contacts`, at most [`batch`] of them. One outcome for each.
pub fn send(target: SyncTarget, login: &Login, contacts: &[Contact]) -> Vec<Outcome> {
    send_to(agent(), address(target), target, login, contacts)
}

/// Ask the service whether it knows the login, without sending a contact.
/// eQSL and HRDLOG.net publish no way to ask.
pub fn check(target: SyncTarget, login: &Login) -> Result<String, String> {
    check_at(agent(), address(target), target, login)
}

fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| build(true))
}

fn build(https_only: bool) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .https_only(https_only)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(LONGEST))
        .user_agent(concat!("FathomLogger/", env!("CARGO_PKG_VERSION")))
        .tls_config(tls)
        .build()
        .into()
}

struct Answer {
    status: u16,
    text: String,
}

fn read(sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Answer, String> {
    // The library's own words can hold an address, never what was sent.
    let answer = sent.map_err(|e| format!("could not be reached: {e}"))?;
    let status = answer.status().as_u16();
    let mut bytes = Vec::new();
    answer
        .into_body()
        .into_reader()
        .take(MAX_ANSWER)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("stopped answering: {e}"))?;
    Ok(Answer {
        status,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// A service's words, short enough and safe to show.
fn said(text: &str) -> String {
    let plain: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_SAID)
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn send_to(
    agent: &Agent,
    at: &str,
    target: SyncTarget,
    login: &Login,
    contacts: &[Contact],
) -> Vec<Outcome> {
    if target == SyncTarget::ClubLog {
        return club_log(agent, at, login, contacts);
    }
    contacts
        .iter()
        .map(|contact| match target {
            SyncTarget::Qrz => qrz(agent, at, login, contact),
            SyncTarget::Eqsl => eqsl(agent, at, login, contact),
            SyncTarget::Hrdlog => hrdlog(agent, at, login, contact),
            _ => Outcome::Later("this service cannot be sent to yet".into()),
        })
        .collect()
}

fn check_at(agent: &Agent, at: &str, target: SyncTarget, login: &Login) -> Result<String, String> {
    match target {
        SyncTarget::Qrz => {
            let form = [("KEY", login.secret), ("ACTION", "STATUS")];
            let answer = read(agent.post(at).send_form(form))?;
            let result = pair(&answer.text, "RESULT").unwrap_or_default();
            if answer.status == 200 && result == "OK" {
                Ok("QRZ accepts the key".into())
            } else {
                let why = pair(&answer.text, "REASON").unwrap_or(result);
                Err(format!("QRZ did not accept the key: {}", said(&why)))
            }
        }
        SyncTarget::ClubLog => {
            // The first request Club Log's own guide suggests.
            let answer = read(
                agent
                    .get(format!("{at}/dxcc/lookup"))
                    .query("call", login.call)
                    .header("Authorization", format!("Bearer {}", login.secret))
                    .call(),
            )?;
            match answer.status {
                200 => Ok("Club Log accepts the token".into()),
                401 => Err("Club Log does not accept the token".into()),
                _ => Err(club_log_said(&answer)),
            }
        }
        _ => Err("this service has no way to check without sending a contact".into()),
    }
}

/// One value of a `NAME=value&NAME=value` answer.
fn pair(text: &str, name: &str) -> Option<String> {
    text.trim().split('&').find_map(|part| {
        let (key, value) = part.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| unescape(value))
    })
}

fn unescape(value: &str) -> String {
    let mut out = Vec::new();
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(bytes.get(i + 1)), hex(bytes.get(i + 2))) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                i += 2;
            }
            (b'+', _, _) => out.push(b' '),
            (b, _, _) => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What a service having the contact already means. One it got from here and
/// that was corrected since still has the old details there.
fn had(service: &str, contact: &Contact) -> Outcome {
    match contact.before {
        None => Outcome::Sent,
        Some(_) => Outcome::Refused(format!(
            "{service} keeps the contact as it was first sent. Correct it on its website too"
        )),
    }
}

fn qrz(agent: &Agent, at: &str, login: &Login, contact: &Contact) -> Outcome {
    // No OPTION=REPLACE: QRZ warns that it drops a confirmation.
    let form = [
        ("KEY", login.secret),
        ("ACTION", "INSERT"),
        ("ADIF", contact.adif.trim()),
    ];
    let answer = match read(agent.post(at).send_form(form)) {
        Ok(answer) => answer,
        Err(why) => return Outcome::Later(format!("QRZ {why}")),
    };
    let result = pair(&answer.text, "RESULT").unwrap_or_default();
    let reason = said(&pair(&answer.text, "REASON").unwrap_or_default());
    let low = reason.to_ascii_lowercase();
    match result.as_str() {
        _ if answer.status != 200 => {
            Outcome::Later(format!("QRZ answered with code {}", answer.status))
        }
        "OK" | "REPLACE" => Outcome::Sent,
        "AUTH" => Outcome::Later(format!("QRZ did not accept the key. {reason}")),
        "FAIL" if low.contains("duplicate") => had("QRZ", contact),
        "FAIL" if low.contains("key") || low.contains("subscription") => {
            Outcome::Later(format!("QRZ did not accept the key. {reason}"))
        }
        "FAIL" => Outcome::Refused(format!("QRZ refused it: {reason}")),
        _ => Outcome::Later("QRZ gave an answer this app does not know".into()),
    }
}

/// Club Log's error, as its code and its words.
fn club_log_said(answer: &Answer) -> String {
    let body: Value = serde_json::from_str(&answer.text).unwrap_or_default();
    let inner = body.get("error").filter(|e| e.is_object()).unwrap_or(&body);
    let word = |name: &str| inner.get(name).and_then(Value::as_str).unwrap_or_default();
    let words = said(&format!("{} {}", word("code"), word("message")));
    format!("Club Log answered with code {}. {words}", answer.status)
}

fn club_log(agent: &Agent, at: &str, login: &Login, contacts: &[Contact]) -> Vec<Outcome> {
    let all = |outcome: Outcome| vec![outcome; contacts.len()];
    let qsos: Vec<Value> = contacts
        .iter()
        .map(|c| json!({"call": login.call, "adif": c.adif.trim()}))
        .collect();
    let answer = read(
        agent
            .post(format!("{at}/qso/batch"))
            .header("Authorization", format!("Bearer {}", login.secret))
            .content_type("application/json")
            .send(json!({ "qsos": qsos }).to_string()),
    );
    let answer = match answer {
        Ok(answer) => answer,
        Err(why) => return all(Outcome::Later(format!("Club Log {why}"))),
    };
    match answer.status {
        200..=299 => {}
        401 => return all(Outcome::Later("Club Log does not accept the token".into())),
        403 => {
            let why = format!("{} is not a call of the token's account", login.call);
            return all(Outcome::Later(why));
        }
        429 => {
            let why = "Club Log takes no more for now. Try again later";
            return all(Outcome::Later(why.into()));
        }
        _ => return all(Outcome::Later(club_log_said(&answer))),
    }
    // One result for each contact, in order. The article does not name the
    // list, so any one list of the right length will do, and nothing else.
    let body: Value = serde_json::from_str(&answer.text).unwrap_or_default();
    let list = body.as_array().or_else(|| {
        body.as_object()?
            .values()
            .filter_map(Value::as_array)
            .find(|list| list.len() == contacts.len())
    });
    let Some(list) = list.filter(|list| list.len() == contacts.len()) else {
        let why = "Club Log gave an answer this app does not know";
        return all(Outcome::Later(why.into()));
    };
    list.iter()
        .map(|one| {
            let word = |name: &str| one.get(name).and_then(Value::as_str).unwrap_or_default();
            match word("status") {
                "created" if one.get("qsoid").is_none_or(Value::is_null) => Outcome::Later(
                    "The token is in test mode, so Club Log kept nothing. Use a normal token"
                        .into(),
                ),
                "created" | "duplicate" | "updated" => Outcome::Sent,
                "rejected" => {
                    Outcome::Refused(format!("Club Log refused it: {}", said(word("message"))))
                }
                _ => Outcome::Later("Club Log gave an answer this app does not know".into()),
            }
        })
        .collect()
}

fn eqsl(agent: &Agent, at: &str, login: &Login, contact: &Contact) -> Outcome {
    let mut adif = contact.adif.trim().to_string();
    if !login.nickname.is_empty() {
        if let Ok(mut file) = fathomlogger_adif::parse(&adif) {
            for record in &mut file.records {
                record.push(AdifField::new("APP_EQSL_QTH_NICKNAME", login.nickname));
            }
            adif = fathomlogger_adif::write(&AdifFile {
                header: Vec::new(),
                records: file.records,
            });
        }
    }
    let file = format!(
        "FathomLogger\n<PROGRAMID:12>FathomLogger<EOH>\n{}",
        adif.trim()
    );
    let mut id = [0; 16];
    if let Err(e) = getrandom::fill(&mut id) {
        return Outcome::Later(e.to_string());
    }
    let edge: String = id.iter().map(|b| format!("{b:02x}")).collect();
    let mut body = String::new();
    for (name, value) in [("EQSL_USER", login.call), ("EQSL_PSWD", login.secret)] {
        body += &format!(
            "--{edge}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        );
    }
    body += &format!(
        "--{edge}\r\nContent-Disposition: form-data; name=\"Filename\"; filename=\"fathomlogger.adi\"\r\nContent-Type: text/plain\r\n\r\n{file}\r\n--{edge}--\r\n"
    );
    let sent = agent
        .post(at)
        .content_type(format!("multipart/form-data; boundary={edge}"))
        .send(body);
    let answer = match read(sent) {
        Ok(answer) if answer.status == 200 => answer.text,
        Ok(answer) => {
            return Outcome::Later(format!("eQSL answered with code {}", answer.status));
        }
        Err(why) => return Outcome::Later(format!("eQSL {why}")),
    };
    let find = |word: &str| {
        let from = answer.find(word)?;
        let line = &answer[from..];
        Some(said(&line[..line.find(['<', '\n']).unwrap_or(line.len())]))
    };
    let low = answer.to_ascii_lowercase();
    if low.contains("result: 1 out of 1 records added") {
        return Outcome::Sent;
    }
    if low.contains("bad record: duplicate") {
        return had("eQSL", contact);
    }
    if let Some(why) = find("Error:") {
        // An account that does not cover the date is about this contact only.
        return if why.contains("for date") {
            Outcome::Refused(format!("eQSL: {why}"))
        } else {
            Outcome::Later(format!("eQSL: {why}"))
        };
    }
    match find("Warning:") {
        Some(why) => Outcome::Refused(format!("eQSL refused it: {why}")),
        None => Outcome::Later("eQSL gave an answer this app does not know".into()),
    }
}

fn hrdlog(agent: &Agent, at: &str, login: &Login, contact: &Contact) -> Outcome {
    let app = concat!("FathomLogger ", env!("CARGO_PKG_VERSION"));
    let base = [
        ("Callsign", login.call),
        ("Code", login.secret),
        ("App", app),
        ("ADIFData", contact.adif.trim()),
    ];
    let ask = |more: &[(&str, &str)]| {
        let form: Vec<_> = base.iter().chain(more).copied().collect();
        match read(agent.post(at).send_form(form)) {
            Ok(answer) if answer.status == 200 => Ok(answer.text),
            Ok(answer) => Err(format!("HRDLOG answered with code {}", answer.status)),
            Err(why) => Err(format!("HRDLOG {why}")),
        }
    };
    let told = |answer: &str, name: &str| {
        let (_, rest) = answer.split_once(&format!("<{name}>"))?;
        Some(said(rest.split_once("</")?.0))
    };
    // A corrected contact replaces the one sent before.
    if let Some(key) = contact.before.as_deref().and_then(key_of) {
        match ask(&[("Cmd", "UPDATE"), ("ADIFKey", &key)]) {
            Err(why) => return Outcome::Later(why),
            Ok(answer) if told(&answer, "update").as_deref() == Some("1") => return Outcome::Sent,
            Ok(answer) => match told(&answer, "error") {
                Some(why) if why.contains("Unable to find") => {}
                Some(why) => return hrdlog_refused(&why),
                None => {
                    return Outcome::Later("HRDLOG gave an answer this app does not know".into())
                }
            },
        }
    }
    let answer = match ask(&[]) {
        Ok(answer) => answer,
        Err(why) => return Outcome::Later(why),
    };
    match (told(&answer, "insert").as_deref(), told(&answer, "error")) {
        (_, Some(why)) => hrdlog_refused(&why),
        (Some("1"), _) => Outcome::Sent,
        (Some("0"), _) => had("HRDLOG", contact),
        _ => Outcome::Later("HRDLOG gave an answer this app does not know".into()),
    }
}

fn hrdlog_refused(why: &str) -> Outcome {
    if why.contains("Unknown user") {
        Outcome::Later("HRDLOG does not accept the call and upload code".into())
    } else {
        Outcome::Refused(format!("HRDLOG refused it: {why}"))
    }
}

/// The fields HRDLOG.net finds a contact by.
fn key_of(adif: &str) -> Option<String> {
    let mut file = fathomlogger_adif::parse(adif).ok()?;
    let mut record = file.records.pop()?;
    record.retain(|f| {
        ["CALL", "QSO_DATE", "TIME_ON"]
            .iter()
            .any(|n| f.name.eq_ignore_ascii_case(n))
    });
    (record.len() == 3).then(|| {
        fathomlogger_adif::write(&AdifFile {
            header: Vec::new(),
            records: vec![record],
        })
        .trim()
        .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    /// A service on this computer that gives `answers` in turn and hands back
    /// each request as its first line, headers and body.
    fn service(answers: &[(u16, &str)]) -> (String, JoinHandle<Vec<(String, String)>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let answers: Vec<_> = answers.iter().map(|(s, t)| (*s, t.to_string())).collect();
        let handle = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, text) in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    head += &line;
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status} X\r\nLocation: http://127.0.0.1:9/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                )
                .unwrap();
                asked.push((head, String::from_utf8(body).unwrap()));
            }
            asked
        });
        (at, handle)
    }

    const LOGIN: Login = Login {
        call: "N0CALL",
        secret: "s3cret&",
        nickname: "",
    };

    fn contact(before: Option<&str>) -> Contact {
        Contact {
            adif: "<CALL:5>K1ABC<QSO_DATE:8>20261220<TIME_ON:4>1300<BAND:3>20M<EOR>".into(),
            before: before.map(Into::into),
        }
    }

    /// What `target` makes of each answer, one contact each.
    fn made_of(target: SyncTarget, answers: &[(u16, &str)], before: Option<&str>) -> Vec<Outcome> {
        let agent = build(false);
        answers
            .iter()
            .map(|answer| {
                let (at, handle) = service(&[*answer]);
                let got = send_to(&agent, &at, target, &LOGIN, &[contact(before)]);
                handle.join().unwrap();
                got.into_iter().next().unwrap()
            })
            .collect()
    }

    fn kinds(outcomes: &[Outcome]) -> String {
        outcomes
            .iter()
            .map(|o| match o {
                Outcome::Sent => 'S',
                Outcome::Later(_) => 'L',
                Outcome::Refused(_) => 'R',
            })
            .collect()
    }

    #[test]
    fn qrz_answers_are_told_apart() {
        let answers = [
            (200, "RESULT=OK&LOGID=130877825&COUNT=1"),
            (
                200,
                "RESULT=FAIL&REASON=Unable to add QSO to database: duplicate&COUNT=0",
            ),
            (200, "RESULT=FAIL&REASON=wrong+date%20range"),
            (200, "RESULT=FAIL&REASON=invalid api key"),
            (200, "RESULT=AUTH&REASON=x"),
            (500, "RESULT=OK"),
            (302, "RESULT=OK"),
            (200, "<html>hello</html>"),
        ];
        let got = made_of(SyncTarget::Qrz, &answers, None);
        assert_eq!(kinds(&got), "SSRLLLLL");
        assert_eq!(
            got[2],
            Outcome::Refused("QRZ refused it: wrong date range".into())
        );
        // A correction QRZ did not take is not reported as sent.
        assert_eq!(
            kinds(&made_of(SyncTarget::Qrz, &answers[1..2], Some("x"))),
            "R"
        );
    }

    #[test]
    fn qrz_gets_its_key_and_the_contact_and_no_wish_to_replace() {
        let (at, handle) = service(&[(200, "RESULT=OK"), (200, "RESULT=OK&DATA=x")]);
        let agent = build(false);
        send_to(&agent, &at, SyncTarget::Qrz, &LOGIN, &[contact(None)]);
        check_at(&agent, &at, SyncTarget::Qrz, &LOGIN).unwrap();
        let asked = handle.join().unwrap();
        assert!(asked[0].0.starts_with("POST / "));
        assert!(asked[0]
            .0
            .to_lowercase()
            .contains("user-agent: fathomlogger/"));
        let body = &asked[0].1;
        assert!(
            body.starts_with("KEY=s3cret%26&ACTION=INSERT&ADIF="),
            "{body}"
        );
        assert!(!body.contains("REPLACE"));
        assert_eq!(asked[1].1, "KEY=s3cret%26&ACTION=STATUS");
    }

    #[test]
    fn club_log_gives_each_contact_its_own_result() {
        let body = r#"{"accepted":2,"results":[{"status":"created","qsoid":7},{"status":"rejected","message":"no band"},{"status":"duplicate","qsoid":8}]}"#;
        let (at, handle) = service(&[(200, body)]);
        let agent = build(false);
        let three = [contact(None), contact(None), contact(None)];
        let got = send_to(&agent, &at, SyncTarget::ClubLog, &LOGIN, &three);
        assert_eq!(kinds(&got), "SRS");
        let (head, body) = handle.join().unwrap().remove(0);
        assert!(head.starts_with("POST /qso/batch "));
        assert!(head.contains("Bearer s3cret&"));
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["qsos"].as_array().unwrap().len(), 3);
        assert_eq!(body["qsos"][0]["call"], "N0CALL");

        let answers = [
            (201, r#"[{"status":"updated","qsoid":7}]"#),
            (200, r#"{"results":[{"status":"created","qsoid":null}]}"#),
            (200, r#"{"results":[]}"#),
            (401, r#"{"error":{"code":"unauthorised","message":"no"}}"#),
            (403, "{}"),
            (422, "{}"),
            (429, "{}"),
            (200, "not json"),
        ];
        let got = made_of(SyncTarget::ClubLog, &answers, Some("x"));
        assert_eq!(kinds(&got), "SLLLLLLL");
    }

    #[test]
    fn eqsl_pages_are_read() {
        let answers = [
            (200, "<!-- x -->Information: Received 9 bytes<BR>Result: 1 out of 1 records added<BR>"),
            (200, "Warning: Y=2026 M=12 D=20 K1ABC Bad record: Duplicate<BR>Result: 0 out of 1 records added"),
            (200, "Warning: Y=2026 M=12 D=20 Bad Mode: XX<BR>Result: 0 out of 1 records added"),
            (200, "Error: No match on eQSL_User/eQSL_Pswd for date 20261220 13:00<BR>"),
            (200, "Error: No match on eQSL_User/eQSL_Pswd<BR>"),
            (200, "Error: The system is down until 1300<BR>"),
            (503, "Result: 1 out of 1 records added"),
            (200, ""),
        ];
        let got = made_of(SyncTarget::Eqsl, &answers, None);
        assert_eq!(kinds(&got), "SSRRLLLL");
        assert_eq!(
            got[2],
            Outcome::Refused("eQSL refused it: Warning: Y=2026 M=12 D=20 Bad Mode: XX".into())
        );
    }

    #[test]
    fn eqsl_gets_one_file_and_the_account_it_belongs_to() {
        let (at, handle) = service(&[(200, "")]);
        let login = Login {
            nickname: "Cabin",
            ..LOGIN
        };
        let agent = build(false);
        send_to(&agent, &at, SyncTarget::Eqsl, &login, &[contact(None)]);
        let (head, body) = handle.join().unwrap().remove(0);
        assert!(
            !head.contains("s3cret"),
            "the password is not in the address"
        );
        assert!(body.contains("name=\"EQSL_PSWD\"\r\n\r\ns3cret&\r\n"));
        assert!(body.contains("name=\"Filename\"; filename=\"fathomlogger.adi\""));
        assert!(body.contains("<APP_EQSL_QTH_NICKNAME:5>Cabin"));
        assert!(body.contains("K1ABC"));
    }

    #[test]
    fn hrdlog_answers_are_told_apart_and_a_correction_replaces() {
        let xml = |inner: &str| {
            format!("<?xml version=\"1.0\" ?>\n<HrdLog xmlns=\"http://xml.hrdlog.com\">\n<NewEntry>\n{inner}</NewEntry>\n</HrdLog>")
        };
        let ok = xml("<insert>1</insert>\n<id>123456</id>");
        let (dup, user) = (
            xml("<insert>0</insert>"),
            xml("<error>Unknown user</error>"),
        );
        let odd = xml("<error>Bad band</error>");
        let answers = [
            (200, ok.as_str()),
            (200, &dup),
            (200, &user),
            (200, &odd),
            (500, &ok),
            (200, "hello"),
        ];
        let got = made_of(SyncTarget::Hrdlog, &answers, None);
        assert_eq!(kinds(&got), "SSLRLL");

        let updated = xml("<update>1</update>\n<id>123456</id>");
        let lost = xml("<error>Unable to find QSO</error>");
        let (at, handle) = service(&[(200, &updated), (200, &lost), (200, &ok)]);
        let agent = build(false);
        let old = "<CALL:5>K1ABD<QSO_DATE:8>20261220<TIME_ON:4>1300<BAND:3>20M<EOR>";
        for _ in 0..2 {
            let got = send_to(
                &agent,
                &at,
                SyncTarget::Hrdlog,
                &LOGIN,
                &[contact(Some(old))],
            );
            assert_eq!(kinds(&got), "S");
        }
        let asked = handle.join().unwrap();
        assert!(asked[0].1.contains("&Cmd=UPDATE&ADIFKey=") && asked[0].1.contains("K1ABD"));
        assert!(!asked[2].1.contains("Cmd="), "then it is added");
    }

    #[test]
    fn a_service_that_is_away_loses_nothing_and_plain_http_is_never_used() {
        let gone = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", gone.local_addr().unwrap());
        drop(gone);
        for target in [
            SyncTarget::Qrz,
            SyncTarget::ClubLog,
            SyncTarget::Eqsl,
            SyncTarget::Hrdlog,
        ] {
            let got = send_to(&build(false), &at, target, &LOGIN, &[contact(None)]);
            assert_eq!(kinds(&got), "L");
            let Outcome::Later(why) = &got[0] else {
                panic!()
            };
            assert!(!why.contains("s3cret"));
            assert!(address(target).starts_with("https://"));
        }
        let (at, _handle) = service(&[(200, "RESULT=OK")]);
        let got = send_to(&build(true), &at, SyncTarget::Qrz, &LOGIN, &[contact(None)]);
        assert_eq!(kinds(&got), "L");
    }
}
