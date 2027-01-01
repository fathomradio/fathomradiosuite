//! Spot alerts on a phone, through Pushover or ntfy. Written from
//! <https://pushover.net/api> and <https://docs.ntfy.sh/publish/>.
//!
//! Both are off until the operator adds an account and switches one on, and
//! each says by itself which feeds may use it. The keys are kept in the
//! system's password store and never shown or logged. An alert's own line is
//! all that is sent. Alerts close together become one message, so a busy band
//! does not use up an account.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ureq::Agent;

use crate::services::{agent, read, said};
use crate::uploads::{forget_secret, read_secret, save_secret};

const PUSHOVER: &str = "https://api.pushover.net/1/messages.json";
const TITLE: &str = "FathomLogger";
/// No more than one message in this time.
const GAP_MS: i64 = 60_000;
/// After "too many", nothing goes out for this long.
const PAUSE_MS: i64 = 3_600_000;
/// Pushover takes 1,024 characters.
const LONGEST: usize = 1_000;
/// Lines that can wait for the next message. More are only counted.
const MOST: usize = 20;
/// An alert that could not be sent for this long is old news.
const STALE_MS: i64 = 600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    Pushover,
    Ntfy,
}

impl Service {
    fn name(self) -> &'static str {
        match self {
            Service::Pushover => "Pushover",
            Service::Ntfy => "ntfy",
        }
    }

    fn secret(self) -> &'static str {
        match self {
            Service::Pushover => "phone pushover",
            Service::Ntfy => "phone ntfy",
        }
    }
}

/// Which feeds' alerts may start something outside the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub cluster: bool,
    pub suite: bool,
    pub parks: bool,
}

impl Default for Feeds {
    fn default() -> Self {
        Self {
            cluster: true,
            suite: true,
            parks: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Choice {
    pub on: bool,
    #[serde(flatten)]
    pub feeds: Feeds,
    /// An account is in the password store.
    pub saved: bool,
}

/// What one service needs. Kept whole in the password store: whoever knows an
/// ntfy topic can read it.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    /// Pushover: the application's token. ntfy: an access token, or empty.
    pub token: String,
    /// Pushover: the user key. ntfy: the topic.
    pub to: String,
    /// Pushover: one device, or empty for all. ntfy: the server.
    pub place: String,
}

/// One alert, with the feeds it came from.
#[derive(Clone, Debug, Deserialize)]
pub struct Line {
    pub text: String,
    #[serde(flatten)]
    pub from: Feeds,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneView {
    pub service: Service,
    #[serde(flatten)]
    pub choice: Choice,
    pub sent: usize,
    /// Alerts waiting for the next message.
    pub waiting: usize,
    pub problem: String,
}

#[derive(Default)]
struct Stand {
    choice: Choice,
    waiting: Vec<(i64, String)>,
    left_out: usize,
    /// Nothing goes out before this.
    after_ms: i64,
    /// Stopped until the operator changes something.
    stopped: bool,
    sent: usize,
    problem: String,
}

enum Trouble {
    /// The account or message is wrong. Asking again would not help.
    Refused(String),
    /// Too many for now.
    Slow(String),
    Away(String),
}

impl Trouble {
    fn words(self) -> String {
        match self {
            Trouble::Refused(w) | Trouble::Slow(w) | Trouble::Away(w) => w,
        }
    }
}

pub struct Phone {
    file: PathBuf,
    all: Mutex<BTreeMap<Service, Stand>>,
    /// One message at a time.
    sending: Mutex<()>,
}

impl Phone {
    pub fn open(logbook: &Path) -> Self {
        let file = logbook.with_extension("phone.json");
        let mut kept: BTreeMap<Service, Choice> = std::fs::read(&file)
            .ok()
            .and_then(|t| serde_json::from_slice(&t).ok())
            .unwrap_or_default();
        let all = [Service::Pushover, Service::Ntfy].map(|s| {
            let choice = kept.remove(&s).unwrap_or_default();
            (
                s,
                Stand {
                    choice,
                    ..Stand::default()
                },
            )
        });
        Self {
            file,
            all: Mutex::new(all.into()),
            sending: Mutex::new(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<Service, Stand>> {
        self.all.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn view(&self) -> Vec<PhoneView> {
        let row = |(service, s): (&Service, &Stand)| PhoneView {
            service: *service,
            choice: s.choice.clone(),
            sent: s.sent,
            waiting: s.waiting.len() + s.left_out,
            problem: s.problem.clone(),
        };
        self.lock().iter().map(row).collect()
    }

    fn change(&self, service: Service, change: impl FnOnce(&mut Choice)) -> Result<(), String> {
        let mut all = self.lock();
        let stand = all.entry(service).or_default();
        change(&mut stand.choice);
        (stand.stopped, stand.after_ms) = (false, 0);
        stand.problem.clear();
        if !stand.choice.on {
            stand.waiting.clear();
            stand.left_out = 0;
        }
        let kept: BTreeMap<Service, Choice> = all
            .iter()
            .map(|(s, stand)| (*s, stand.choice.clone()))
            .collect();
        let text = serde_json::to_vec_pretty(&kept).map_err(|e| e.to_string())?;
        crate::keep::write(&self.file, text).map_err(|e| format!("cannot keep the choice: {e}"))
    }

    pub fn set(&self, service: Service, on: bool, feeds: Feeds) -> Result<(), String> {
        if on && !self.lock().get(&service).is_some_and(|s| s.choice.saved) {
            return Err(format!("add your {} account first", service.name()));
        }
        self.change(service, |c| (c.on, c.feeds) = (on, feeds))
    }

    pub fn set_account(&self, service: Service, account: Account) -> Result<(), String> {
        let account = checked(service, account)?;
        let text = serde_json::to_string(&account).map_err(|e| e.to_string())?;
        save_secret(service.secret(), &text)?;
        self.change(service, |c| c.saved = true)
    }

    pub fn forget(&self, service: Service) -> Result<(), String> {
        forget_secret(service.secret())?;
        self.change(service, |c| (c.on, c.saved) = (false, false))
    }

    /// Send one message now, to try the account. It does not have to be on.
    pub fn test(&self, service: Service) -> Result<(), String> {
        let account = account(service)?;
        let _one = self.sending.lock().unwrap_or_else(|p| p.into_inner());
        send(
            agent(),
            PUSHOVER,
            service,
            &account,
            "This is a test. Spot alerts will look like this.",
        )
        .map_err(Trouble::words)?;
        // It works again.
        self.change(service, |_| {})
    }

    /// Note alerts for each service that is on and may have them.
    pub fn alert(&self, lines: &[Line], now_ms: i64) {
        for stand in self.lock().values_mut() {
            let c = &stand.choice;
            if !c.on || stand.stopped {
                continue;
            }
            for line in lines {
                let (may, from) = (c.feeds, line.from);
                if !(may.cluster && from.cluster
                    || may.suite && from.suite
                    || may.parks && from.parks)
                {
                    continue;
                }
                if stand.waiting.len() < MOST {
                    stand.waiting.push((now_ms, said(&line.text)));
                } else {
                    stand.left_out += 1;
                }
            }
        }
    }

    /// Send what waits and may go out now.
    pub fn flush(&self, now_ms: i64) {
        // Old lines are dropped when it asks again.
        if crate::net::is_off() {
            return;
        }
        self.flush_with(now_ms, |service, text| {
            let account = account(service).map_err(Trouble::Refused)?;
            send(agent(), PUSHOVER, service, &account, text)
        });
    }

    fn flush_with(&self, now_ms: i64, send: impl Fn(Service, &str) -> Result<(), Trouble>) {
        let _one = self.sending.lock().unwrap_or_else(|p| p.into_inner());
        for service in [Service::Pushover, Service::Ntfy] {
            let (lines, left_out) = {
                let mut all = self.lock();
                let stand = all.entry(service).or_default();
                stand.waiting.retain(|(at, _)| now_ms - at < STALE_MS);
                if stand.waiting.is_empty() || now_ms < stand.after_ms {
                    continue;
                }
                stand.after_ms = now_ms + GAP_MS;
                (
                    std::mem::take(&mut stand.waiting),
                    std::mem::take(&mut stand.left_out),
                )
            };
            // Without the lock, as the service may be slow.
            let done = send(service, &message(&lines, left_out));
            let mut all = self.lock();
            let stand = all.entry(service).or_default();
            match done {
                Ok(()) => {
                    stand.sent += 1;
                    stand.problem.clear();
                }
                Err(Trouble::Refused(why)) => {
                    stand.stopped = true;
                    stand.problem = why;
                }
                Err(Trouble::Slow(why)) => {
                    stand.after_ms = now_ms + PAUSE_MS;
                    stand.problem = why;
                }
                Err(Trouble::Away(why)) => {
                    stand.problem = why;
                    if stand.choice.on {
                        stand.waiting.splice(0..0, lines);
                        stand.left_out += left_out;
                    }
                }
            }
        }
    }
}

fn account(service: Service) -> Result<Account, String> {
    let text = read_secret(service.secret())?;
    serde_json::from_str(&text).map_err(|_| format!("add your {} account again", service.name()))
}

fn checked(service: Service, account: Account) -> Result<Account, String> {
    let [token, to, place] =
        [account.token, account.to, account.place].map(|t| t.trim().to_string());
    let plain = |t: &str, also: &str| {
        t.len() <= 200
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || also.contains(c))
    };
    match service {
        Service::Pushover => {
            if token.len() != 30 || to.len() != 30 || !plain(&token, "") || !plain(&to, "") {
                return Err("a Pushover token and user key each have 30 letters and digits".into());
            }
            if !plain(&place, "_-,") {
                return Err("a Pushover device name has only letters, digits, _ and -".into());
            }
        }
        Service::Ntfy => {
            if to.is_empty() || to.len() > 64 || !plain(&to, "_-") {
                return Err("an ntfy topic has up to 64 letters, digits, _ and -".into());
            }
            if to.len() < 8 {
                return Err("choose a longer topic. Anyone who guesses it can read it".into());
            }
            if !plain(&token, "_-") {
                return Err("that is not an ntfy access token".into());
            }
            let host = place
                .strip_prefix("https://")
                .unwrap_or(&place)
                .trim_end_matches('/');
            if host.contains("://") || !plain(host, ".-:") {
                return Err("the server is an address such as https://ntfy.sh".into());
            }
            let host = if host.is_empty() { "ntfy.sh" } else { host };
            return Ok(Account {
                token,
                to,
                place: format!("https://{host}/"),
            });
        }
    }
    Ok(Account { token, to, place })
}

fn message(lines: &[(i64, String)], left_out: usize) -> String {
    let mut out = String::new();
    let mut more = left_out;
    for (_, line) in lines {
        if out.chars().count() + line.chars().count() < LONGEST - 20 {
            out.push_str(line);
            out.push('\n');
        } else {
            more += 1;
        }
    }
    if more > 0 {
        out.push_str(&format!("and {more} more"));
    }
    out.trim_end().into()
}

fn send(
    agent: &Agent,
    pushover: &str,
    service: Service,
    account: &Account,
    text: &str,
) -> Result<(), Trouble> {
    let limit = Some(Duration::from_secs(20));
    let sent = match service {
        Service::Pushover => {
            let mut form = vec![
                ("token", account.token.as_str()),
                ("user", &account.to),
                ("title", TITLE),
                ("message", text),
                ("ttl", "3600"),
            ];
            if !account.place.is_empty() {
                form.push(("device", &account.place));
            }
            agent
                .post(pushover)
                .config()
                .timeout_global(limit)
                .build()
                .send_form(form)
        }
        Service::Ntfy => {
            let body = json!({ "topic": account.to, "title": TITLE, "message": text }).to_string();
            let mut request = agent
                .post(&account.place)
                .config()
                .timeout_global(limit)
                .build();
            if !account.token.is_empty() {
                request = request.header("Authorization", format!("Bearer {}", account.token));
            }
            request.send(body)
        }
    };
    let name = service.name();
    // The library's words never hold the keys, which are in the body or a header.
    let answer = read(sent).map_err(|why| Trouble::Away(format!("{name} {why}")))?;
    let v: Value = serde_json::from_str(&answer.text).unwrap_or_default();
    let why = match (&v["errors"][0], &v["error"]) {
        (Value::String(s), _) | (_, Value::String(s)) => format!(": {}", said(s)),
        _ => String::new(),
    };
    match answer.status {
        200 if service == Service::Ntfy || v["status"] == 1 => Ok(()),
        429 => Err(Trouble::Slow(format!(
            "{name} takes no more for now. Alerts go on in an hour"
        ))),
        400..=499 | 200 => Err(Trouble::Refused(format!(
            "{name} did not accept it{why}. Correct the account to go on"
        ))),
        code => Err(Trouble::Away(format!("{name} answered with code {code}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{build, tests::service};
    use std::cell::RefCell;

    fn line(text: &str, cluster: bool) -> Line {
        Line {
            text: text.into(),
            from: Feeds {
                cluster,
                suite: !cluster,
                parks: false,
            },
        }
    }

    #[test]
    fn alerts_close_together_are_one_message_and_a_refusal_stops() {
        let file =
            std::env::temp_dir().join(format!("fathomlogger-phone-{}.sqlite", std::process::id()));
        let phone = Phone::open(&file);
        assert!(
            phone.set(Service::Ntfy, true, Feeds::default()).is_err(),
            "no account yet"
        );
        for s in [Service::Pushover, Service::Ntfy] {
            phone.change(s, |c| (c.on, c.saved) = (true, true)).unwrap();
        }
        phone
            .set(
                Service::Ntfy,
                true,
                Feeds {
                    cluster: false,
                    ..Feeds::default()
                },
            )
            .unwrap();
        let sent = RefCell::new(Vec::new());
        let answer = RefCell::new(None::<fn() -> Trouble>);
        let flush = |now| {
            phone.flush_with(now, |s, text| {
                if let Some(trouble) = *answer.borrow() {
                    return Err(trouble());
                }
                sent.borrow_mut().push((s, text.to_string()));
                Ok(())
            });
            std::mem::take(&mut *sent.borrow_mut())
        };
        phone.alert(&[line("K1ABC 14.025 CW", true)], 0);
        assert_eq!(flush(0), [(Service::Pushover, "K1ABC 14.025 CW".into())]);
        // ntfy may have only what the suite heard.
        phone.alert(
            &[line("K1ABD 7.03 CW", false), line("K1AMXT 7.04 CW", true)],
            1_000,
        );
        assert_eq!(flush(1_000), [(Service::Ntfy, "K1ABD 7.03 CW".into())]);
        assert_eq!(
            flush(60_000),
            [(Service::Pushover, "K1ABD 7.03 CW\nK1AMXT 7.04 CW".into())]
        );

        // Kept while the service is away, dropped once it is old news.
        *answer.borrow_mut() = Some(|| Trouble::Away("away".into()));
        phone.alert(&[line("W1AMXY", true)], 200_000);
        assert!(flush(200_000).is_empty());
        assert_eq!(
            (phone.view()[0].waiting, phone.view()[0].problem.as_str()),
            (1, "away")
        );
        *answer.borrow_mut() = None;
        assert_eq!(flush(260_000).len(), 1);
        phone.alert(&[line("W1AMXY", true)], 300_000);
        assert!(flush(300_000 + STALE_MS).is_empty());

        // Too many pauses it, and a refusal stops it until something is changed.
        let many: Vec<Line> = (0..30)
            .map(|i| line(&format!("N0CALL/{i} {}", "x".repeat(90)), true))
            .collect();
        phone.alert(&many, 1_000_000);
        let text = &flush(1_000_000)[0].1;
        assert!(
            text.chars().count() <= LONGEST && text.ends_with("more"),
            "{text}"
        );
        *answer.borrow_mut() = Some(|| Trouble::Slow("slow".into()));
        phone.alert(&many[..1], 2_000_000);
        assert!(flush(2_000_000).is_empty());
        *answer.borrow_mut() = Some(|| Trouble::Refused("no".into()));
        phone.alert(&many[..1], 2_100_000);
        assert!(flush(2_100_000).is_empty() && phone.view()[0].problem == "slow");
        phone.alert(&many[..1], 2_000_000 + PAUSE_MS);
        flush(2_000_000 + PAUSE_MS);
        phone.alert(&many[..1], 9_000_000);
        assert_eq!(
            (phone.view()[0].problem.as_str(), phone.view()[0].waiting),
            ("no", 0)
        );
        // The choices are kept, and the keys are not in the file.
        let kept = std::fs::read_to_string(file.with_extension("phone.json")).unwrap();
        assert!(kept.contains("\"suite\": true") && !kept.contains("token"));
        assert!(!Phone::open(&file).view()[1].choice.feeds.cluster);
        let _ = std::fs::remove_file(file.with_extension("phone.json"));
    }

    #[test]
    fn each_service_gets_its_own_form_and_its_answers_are_told_apart() {
        let key = "a1".repeat(15);
        let of = |token: &str, to: &str, place: &str| Account {
            token: token.into(),
            to: to.into(),
            place: place.into(),
        };
        assert!(checked(Service::Pushover, of("short", &key, "")).is_err());
        let pushover = checked(Service::Pushover, of(&format!(" {key} "), &key, "phone")).unwrap();
        for bad in [
            of("", "short", ""),
            of("", "a topic", ""),
            of("", "long-topic", "http://example.test"),
            of("", "long-topic", "https://a/b"),
        ] {
            assert!(checked(Service::Ntfy, bad).is_err());
        }
        assert_eq!(
            checked(Service::Ntfy, of("", "long-topic", ""))
                .unwrap()
                .place,
            "https://ntfy.sh/"
        );

        let agent = build(false);
        let (at, asked) = service(&[
            (200, r#"{"status":1,"request":"x"}"#),
            (
                400,
                r#"{"user":"invalid","errors":["user identifier is invalid"],"status":0}"#,
            ),
            (429, "{}"),
            (500, ""),
            (200, r#"{"id":"x"}"#),
            (403, r#"{"code":40301,"error":"forbidden"}"#),
        ]);
        let push = || send(&agent, &at, Service::Pushover, &pushover, "K1ABC & more");
        assert!(push().is_ok());
        assert!(
            matches!(push(), Err(Trouble::Refused(w)) if w.contains("user identifier is invalid"))
        );
        assert!(matches!(push(), Err(Trouble::Slow(_))));
        assert!(matches!(push(), Err(Trouble::Away(_))));
        let ntfy = of("tk_1", "long-topic", &at);
        let push = || send(&agent, "", Service::Ntfy, &ntfy, "K1ABC");
        assert!(push().is_ok());
        assert!(
            matches!(push(), Err(Trouble::Refused(w)) if w.contains("forbidden") && !w.contains("tk_1"))
        );
        let asked = asked.join().unwrap();
        assert!(
            asked[0].1.contains(&format!("token={key}&user={key}"))
                && asked[0].1.contains("device=phone")
        );
        assert!(asked[4].0.contains("Bearer tk_1"));
        let body: Value = serde_json::from_str(&asked[4].1).unwrap();
        assert_eq!(
            (&body["topic"], &body["message"]),
            (&json!("long-topic"), &json!("K1ABC"))
        );
    }
}
