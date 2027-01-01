//! Looking up who a call belongs to: QRZ, HamQTH and Callook, in the order the
//! operator sets, and what the log already has as the backup.
//!
//! Written from QRZ's XML interface specification, HamQTH's API guide and
//! Callook's API reference. Every source starts off. Answers are kept beside
//! the logbook, so a station looked up once is known without a network. A
//! record says where somebody lives, not where they are: for a call with a
//! stroke, such as `N0CALL/P`, only the name is used.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use fathomlogger_core::{app_field, Callsign, Grid, HistoryHint, Qso};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::Agent;

use fathomlogger_ipc::{LookupAnswer, LookupRequest};
use fathomlogger_spots::Home;

use crate::lists::Lists;
use crate::services::{agent, read, said, Answer};
use crate::uploads::{forget_secret, read_secret, save_secret};

const LONGEST: Duration = Duration::from_secs(10);
const DAY_MS: i64 = 86_400_000;
/// How long an answer is used before the source is asked again.
const FRESH_MS: i64 = 30 * DAY_MS;
/// The same for a call the source did not know.
const UNKNOWN_MS: i64 = DAY_MS;
/// How long a source that is away is left alone.
const AWAY_MS: i64 = 60_000;
/// Answers kept. The oldest go first.
const KEPT: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Qrz,
    Hamqth,
    Callook,
    /// The lists of US and Canadian calls kept here. They need no network.
    Lists,
    /// What the operator logged before, always the last.
    Log,
}

/// The sources that are asked over the network, in the usual order.
const ONLINE: [Source; 3] = [Source::Qrz, Source::Hamqth, Source::Callook];

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::Qrz => "QRZ",
            Self::Hamqth => "HamQTH",
            Self::Callook => "Callook",
            Self::Lists => "the call lists",
            Self::Log => "your log",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Qrz => "qrz",
            Self::Hamqth => "hamqth",
            Self::Callook => "callook",
            Self::Lists => "lists",
            Self::Log => "log",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Every online source once, first asked first.
    pub order: Vec<Source>,
    pub on: Vec<Source>,
    /// The QRZ user name. Its password and HamQTH's key are in the system's
    /// password store.
    pub user: String,
    /// The sources whose secret is saved.
    pub saved: Vec<Source>,
    /// Look a call up when the operator leaves the call box.
    pub auto: bool,
    /// Put the name, town, state and county into new contacts.
    pub fill: bool,
    /// Put the home grid in too.
    pub fill_grid: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            order: ONLINE.to_vec(),
            on: Vec::new(),
            user: String::new(),
            saved: Vec::new(),
            auto: true,
            fill: false,
            fill_grid: false,
        }
    }
}

/// What a source says about a station.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Station {
    pub name: String,
    pub qth: String,
    /// A US state, as two letters.
    pub state: String,
    /// The county alone, without the state.
    pub county: String,
    /// The counties the address could be in, when it could be in several.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub counties: Vec<String>,
    pub country: String,
    pub grid: String,
    /// The grid was worked out from an address.
    pub about: bool,
    pub iota: String,
    pub address: Vec<String>,
    pub class: String,
    pub qsl_via: String,
    pub lotw: Option<bool>,
    pub eqsl: Option<bool>,
    pub card: Option<bool>,
    /// Minutes ahead of UTC, without summer time.
    pub offset: Option<i32>,
    /// `42.1000, -72.6000`, only when the grid is known too.
    pub position: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    call: String,
    source: Source,
    at_ms: i64,
    station: Option<Station>,
}

/// Everything known about a call, and who said it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub call: String,
    pub station: Station,
    /// Which source each part came from, such as `name` from `qrz`.
    pub from: BTreeMap<&'static str, Source>,
    /// The call has a stroke, so the place is only where it is at home.
    pub home: bool,
    /// When the oldest online answer used was given, or 0.
    pub asked_ms: i64,
    /// What went wrong at each source.
    pub problems: Vec<String>,
}

/// Text for an answer: one line, not too long.
pub fn one_line(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").chars().take(200).collect()
}

impl Found {
    /// The part of it that another app of the operator asked for. An address,
    /// a position and anything about cards stay here.
    pub fn answer(&self, request: &LookupRequest) -> LookupAnswer {
        let s = &self.station;
        let parts = [&s.qth, &s.state];
        let place: Vec<&str> = parts
            .iter()
            .map(|p| p.as_str())
            .filter(|p| !p.is_empty())
            .collect();
        // Away from home, the place and the grid at home would be wrong.
        let (place, grid) = if self.home {
            (String::new(), String::new())
        } else {
            (one_line(&place.join(", ")), one_line(&s.grid))
        };
        let name = one_line(&s.name);
        if name.is_empty() && place.is_empty() && grid.is_empty() {
            let why = match self.problems.first() {
                Some(why) => one_line(why),
                None => format!("nothing is known about {}", request.call),
            };
            return LookupAnswer::none(request, why);
        }
        let told = [
            ("name", &name),
            ("qth", &place),
            ("state", &place),
            ("grid", &grid),
        ];
        let mut from: Vec<&str> = told
            .iter()
            .filter(|(_, text)| !text.is_empty())
            .filter_map(|(part, _)| self.from.get(part))
            .map(|source| source.name())
            .collect();
        from.sort_unstable();
        from.dedup();
        LookupAnswer {
            request_id: request.request_id.clone(),
            call: request.call.clone(),
            name,
            place,
            grid,
            source: from.join(", "),
            problem: String::new(),
        }
    }
}

/// Why a source gave no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Trouble {
    /// It does not take the account. It is not asked again until that changes.
    Account(String),
    /// Try again after a while.
    Away(String),
}

#[derive(Default)]
struct State {
    settings: Settings,
    kept: HashMap<(String, Source), Kept>,
    /// QRZ's session, reused until it says otherwise.
    session: Option<String>,
    /// Sources not to ask until then, and why.
    resting: HashMap<Source, (i64, String)>,
    /// What QRZ says about the subscription.
    note: String,
}

pub struct Lookups {
    file: PathBuf,
    cache: PathBuf,
    state: Mutex<State>,
    /// One call is looked up at a time.
    asking: Mutex<()>,
    lists: Arc<Lists>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    #[serde(flatten)]
    pub settings: Settings,
    /// Calls with a kept answer.
    pub kept: usize,
    pub note: String,
}

/// The part of a call that is somebody's own: the longest with a digit.
fn home_call(call: &str) -> &str {
    call.split('/')
        .filter(|p| p.chars().any(|c| c.is_ascii_digit()))
        .max_by_key(|p| p.len())
        .unwrap_or(call)
}

/// Whether the FCC gives out calls like this one.
fn american(call: &str) -> bool {
    let mut letters = call.chars();
    match letters.next() {
        Some('K' | 'N' | 'W') => true,
        Some('A') => letters.next().is_some_and(|c| ('A'..='L').contains(&c)),
        _ => false,
    }
}

impl Lookups {
    pub fn open(logbook: &Path, lists: Arc<Lists>) -> Self {
        let file = logbook.with_extension("lookup.json");
        let cache = logbook.with_extension("lookups.jsonl");
        let settings = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice::<Settings>(&text).ok())
            .unwrap_or_default();
        let text = std::fs::read_to_string(&cache).unwrap_or_default();
        // A later line replaces an earlier one, and a broken one is skipped.
        let mut lines = 0;
        let mut kept = HashMap::new();
        for line in text.lines() {
            lines += 1;
            if let Ok(one) = serde_json::from_str::<Kept>(line) {
                kept.insert((one.call.clone(), one.source), one);
            }
        }
        if kept.len() > KEPT || lines > 2 * kept.len() + 100 {
            let mut all: Vec<Kept> = kept.into_values().collect();
            all.sort_by_key(|k| k.at_ms);
            let extra = all.len().saturating_sub(KEPT);
            let all = all.split_off(extra);
            let text: String = all
                .iter()
                .filter_map(|k| Some(serde_json::to_string(k).ok()? + "\n"))
                .collect();
            let _ = std::fs::write(&cache, text);
            kept = all
                .into_iter()
                .map(|k| ((k.call.clone(), k.source), k))
                .collect();
        }
        Self {
            file,
            cache,
            state: Mutex::new(State {
                settings,
                kept,
                ..State::default()
            }),
            asking: Mutex::new(()),
            lists,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn settings(&self) -> SettingsView {
        let state = self.state();
        let calls: std::collections::HashSet<_> = state.kept.keys().map(|(c, _)| c).collect();
        SettingsView {
            settings: state.settings.clone(),
            kept: calls.len(),
            note: state.note.clone(),
        }
    }

    fn keep_settings(&self, state: &mut State, next: Settings) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        crate::keep::write(&self.file, text)
            .map_err(|e| format!("cannot keep the lookup settings: {e}"))?;
        state.settings = next;
        Ok(())
    }

    /// Change which sources are asked, in what order, and what they fill in.
    /// Accounts are left alone.
    pub fn choose(&self, wanted: Settings) -> Result<(), String> {
        let mut order: Vec<Source> = Vec::new();
        for source in wanted.order.into_iter().chain(ONLINE) {
            if ONLINE.contains(&source) && !order.contains(&source) {
                order.push(source);
            }
        }
        let mut state = self.state();
        let next = Settings {
            on: ONLINE
                .into_iter()
                .filter(|s| wanted.on.contains(s))
                .collect(),
            order,
            auto: wanted.auto,
            fill: wanted.fill,
            fill_grid: wanted.fill && wanted.fill_grid,
            ..state.settings.clone()
        };
        self.keep_settings(&mut state, next)
    }

    /// Save the QRZ user name and password, or HamQTH's API key.
    pub fn set_account(&self, source: Source, user: &str, secret: &str) -> Result<(), String> {
        let (user, secret) = (user.trim(), secret.trim());
        if !matches!(source, Source::Qrz | Source::Hamqth) {
            return Err("that source needs no account".into());
        }
        if secret.is_empty() || (source == Source::Qrz && user.is_empty()) {
            return Err("type both the user name and the password".into());
        }
        if user.len() > 100
            || secret.len() > 500
            || (user.to_string() + secret).contains(char::is_control)
        {
            return Err("that is not an account".into());
        }
        save_secret(&self.secret_name(source), secret)?;
        let mut state = self.state();
        let mut next = state.settings.clone();
        if source == Source::Qrz {
            next.user = user.into();
            state.session = None;
            state.note.clear();
        }
        if !next.saved.contains(&source) {
            next.saved.push(source);
        }
        state.resting.remove(&source);
        self.keep_settings(&mut state, next)
    }

    pub fn forget_account(&self, source: Source) -> Result<(), String> {
        forget_secret(&self.secret_name(source))?;
        let mut state = self.state();
        let mut next = state.settings.clone();
        next.saved.retain(|s| *s != source);
        if source == Source::Qrz {
            state.session = None;
            state.note.clear();
        }
        self.keep_settings(&mut state, next)
    }

    fn secret_name(&self, source: Source) -> String {
        format!("lookup {}", source.key())
    }

    /// Forget every kept answer.
    pub fn clear(&self) -> Result<(), String> {
        let mut state = self.state();
        match std::fs::remove_file(&self.cache) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{}: {e}", self.cache.display()));
            }
            _ => {}
        }
        state.kept.clear();
        Ok(())
    }

    fn listed(&self, call: &str) -> Option<(Source, i64, Station)> {
        let (at, station) = self.lists.holder(call)?;
        Some((Source::Lists, at, station))
    }

    /// Where a station is at home, as far as is known here without asking. A
    /// call with a stroke is away from it. The state and the counties are for
    /// US stations only.
    pub fn home(&self, call: &str) -> Option<Home> {
        if call.contains('/') {
            return None;
        }
        let station = self.known(call, None)?.station;
        let grid = Grid::parse(&station.grid).ok();
        let state = Some(station.state).filter(|s| american(call) && !s.is_empty());
        if state.is_none() && grid.is_none() {
            return None;
        }
        let counties = if station.county.is_empty() {
            station.counties
        } else {
            vec![station.county]
        };
        let counties = state.as_ref().map_or_else(Vec::new, |state| {
            counties.iter().map(|c| format!("{state},{c}")).collect()
        });
        Some(Home {
            counties,
            state,
            grid,
        })
    }

    /// What is known about `call` without asking anybody.
    pub fn known(&self, call: &str, log: Option<&HistoryHint>) -> Option<Found> {
        let call = Callsign::parse(call).ok()?;
        let call = call.as_str().to_ascii_uppercase();
        let state = self.state();
        let home = home_call(&call);
        let listed = self.listed(home);
        let answers: Vec<_> = state
            .settings
            .order
            .iter()
            .filter(|s| state.settings.on.contains(s))
            .filter_map(|s| state.kept.get(&(home.to_string(), *s)))
            .filter_map(|k| Some((k.source, k.at_ms, k.station.clone()?)))
            .chain(listed)
            .collect();
        let found = join(&call, answers, log);
        (!found.from.is_empty()).then_some(found)
    }

    /// Look `call` up at the sources that are on, until everything is known.
    /// `again` asks them even when their last answer is recent.
    pub fn look_up(
        &self,
        call: &str,
        log: Option<&HistoryHint>,
        again: bool,
        now_ms: i64,
    ) -> Result<Found, String> {
        if crate::net::is_off() {
            // What was kept is as good as it gets, and no source is to blame.
            return self
                .known(call, log)
                .ok_or_else(|| crate::net::OFFLINE.into());
        }
        self.look_up_by(call, log, again, now_ms, |source, home| {
            self.ask(agent(), source, home)
        })
    }

    fn look_up_by(
        &self,
        call: &str,
        log: Option<&HistoryHint>,
        again: bool,
        now_ms: i64,
        ask: impl Fn(Source, &str) -> Result<Option<Station>, Trouble>,
    ) -> Result<Found, String> {
        let call = Callsign::parse(call).map_err(|e| e.to_string())?;
        let call = call.as_str().to_ascii_uppercase();
        let home = home_call(&call).to_string();
        let _one = self.asking.lock().unwrap_or_else(|p| p.into_inner());
        let settings = self.state().settings.clone();
        let mut problems = Vec::new();
        let mut answers = Vec::new();
        for source in settings.order.iter().copied() {
            if !settings.on.contains(&source) || (source == Source::Callook && !american(&home)) {
                continue;
            }
            // Enough is known. A second source is only for what is missing.
            if join(&call, answers.clone(), None).complete() {
                break;
            }
            let key = (home.clone(), source);
            let (kept, resting) = {
                let state = self.state();
                (
                    state.kept.get(&key).cloned(),
                    state.resting.get(&source).cloned(),
                )
            };
            let fresh = kept.as_ref().is_some_and(|k| {
                let age = now_ms - k.at_ms;
                (0..if k.station.is_some() {
                    FRESH_MS
                } else {
                    UNKNOWN_MS
                })
                    .contains(&age)
            });
            let answer = if fresh && !again {
                kept
            } else if let Some((_, why)) = resting.filter(|(until, _)| now_ms < *until) {
                problems.push(why);
                kept
            } else {
                match ask(source, &home) {
                    Ok(station) => {
                        let one = Kept {
                            call: home.clone(),
                            source,
                            at_ms: now_ms,
                            station,
                        };
                        self.keep(&one);
                        Some(one)
                    }
                    Err(trouble) => {
                        let (until, why) = match trouble {
                            Trouble::Account(why) => (i64::MAX, why),
                            Trouble::Away(why) => (now_ms + AWAY_MS, why),
                        };
                        self.state().resting.insert(source, (until, why.clone()));
                        problems.push(why);
                        kept
                    }
                }
            };
            if let Some((at, station)) = answer.and_then(|k| Some((k.at_ms, k.station?))) {
                answers.push((source, at, station));
            }
        }
        answers.extend(self.listed(&home));
        let mut found = join(&call, answers, log);
        found.problems = problems;
        Ok(found)
    }

    fn keep(&self, one: &Kept) {
        let mut state = self.state();
        state
            .kept
            .insert((one.call.clone(), one.source), one.clone());
        // Losing the file costs another question, nothing more.
        if let Ok(line) = serde_json::to_string(one) {
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.cache)
                .and_then(|mut f| f.write_all((line + "\n").as_bytes()));
        }
    }

    /// Put what is known into a new contact, where the operator asked for it
    /// and the contact says nothing itself. `there` is false when the station
    /// is in a park or on a summit, and so not at home.
    pub fn fill(&self, qso: &mut Qso, log: Option<&HistoryHint>, there: bool) {
        let settings = self.state().settings.clone();
        if settings.fill {
            self.fill_in(qso, log, there, settings.fill_grid);
        }
    }

    /// Put a name into a contact already in the log, and today's place too
    /// with `place`. What an earlier fill noted stays noted.
    pub fn fill_old(
        &self,
        qso: &mut Qso,
        log: Option<&HistoryHint>,
        there: bool,
        place: bool,
        grid: bool,
    ) {
        self.fill_in(qso, log, there && place, grid);
    }

    fn fill_in(&self, qso: &mut Qso, log: Option<&HistoryHint>, there: bool, with_grid: bool) {
        let Some(found) = self.known(qso.call.as_str(), log) else {
            return;
        };
        let station = &found.station;
        // An earlier contact's place may be from a trip, so only a service's
        // is used. The log gives the name.
        let asked = |part: &str| found.from.get(part).is_some_and(|s| *s != Source::Log);
        let mut used: Vec<String> = Vec::new();
        let mut note = |field: &str, part: &str| {
            let source = found.from.get(part).map_or("log", |s| s.key());
            used.push(format!("{field}:{source}"));
        };
        if qso.name.is_none() && !station.name.is_empty() {
            qso.name = Some(station.name.clone());
            note("NAME", "name");
        }
        if !found.home && there {
            if qso.adif_value("QTH").is_none() && asked("qth") {
                qso.set_adif_value("QTH", Some(&station.qth));
                note("QTH", "qth");
            }
            let logged = qso.state.clone();
            if logged.is_none() && asked("state") {
                qso.state = Some(station.state.clone());
                note("STATE", "state");
            }
            let same = logged.is_none_or(|s| s.eq_ignore_ascii_case(&station.state));
            if same && qso.adif_value("CNTY").is_none() && asked("state") && asked("county") {
                let county = format!("{},{}", station.state, station.county);
                qso.set_adif_value("CNTY", Some(&county));
                note("CNTY", "county");
            }
            if with_grid && same && asked("grid") && qso.grid.is_none() {
                // Four characters are all an address is good for.
                let short = station.grid.get(..4).unwrap_or_default();
                let grid = if station.about { short } else { &station.grid };
                if let Ok(grid) = Grid::parse(grid) {
                    qso.grid = Some(grid);
                    note("GRIDSQUARE", "grid");
                }
            }
        }
        if !used.is_empty() {
            let field = app_field("LOOKUP");
            if let Some(before) = qso.adif_value(&field) {
                used.insert(0, before.to_string());
            }
            qso.set_adif_value(&field, Some(&used.join(",")));
        }
    }

    /// Ask a source whether it takes the account.
    pub fn check(&self, source: Source, own_call: &str) -> Result<String, String> {
        self.state().resting.remove(&source);
        let asked = match source {
            Source::Qrz => {
                self.state().session = None;
                self.qrz_login(agent(), QRZ).map(|_| ())
            }
            _ => self.ask(agent(), source, own_call).map(|_| ()),
        };
        match asked {
            Ok(()) => {
                let note = self.state().note.clone();
                Ok(match source {
                    Source::Qrz if !note.is_empty() => {
                        format!("QRZ accepts the password. {note}")
                    }
                    _ => format!("{} answers", source.name()),
                })
            }
            Err(Trouble::Account(why) | Trouble::Away(why)) => Err(why),
        }
    }

    fn ask(&self, agent: &Agent, source: Source, call: &str) -> Result<Option<Station>, Trouble> {
        match source {
            Source::Qrz => self.qrz(agent, QRZ, call),
            Source::Hamqth => hamqth(agent, HAMQTH, &self.secret(source)?, call),
            Source::Callook => callook(agent, CALLOOK, call),
            Source::Lists | Source::Log => Ok(None),
        }
    }

    fn secret(&self, source: Source) -> Result<String, Trouble> {
        if !self.state().settings.saved.contains(&source) {
            return Err(Trouble::Account(format!(
                "{} needs an account. Add it in Settings",
                source.name()
            )));
        }
        read_secret(&self.secret_name(source)).map_err(Trouble::Away)
    }

    fn qrz_login(&self, agent: &Agent, at: &str) -> Result<String, Trouble> {
        let secret = self.secret(Source::Qrz)?;
        let user = self.state().settings.user.clone();
        self.qrz_session(agent, at, &user, &secret)
    }

    fn qrz_session(
        &self,
        agent: &Agent,
        at: &str,
        user: &str,
        secret: &str,
    ) -> Result<String, Trouble> {
        let app = concat!("FathomLogger", env!("CARGO_PKG_VERSION"));
        let form = [("username", user), ("password", secret), ("agent", app)];
        let answer = qrz_ask(agent, at, &form)?;
        let session = node(&answer, "Session").unwrap_or_default();
        let Some(key) = text(session, "Key") else {
            let why = text(session, "Error").unwrap_or_default();
            return Err(Trouble::Account(format!(
                "QRZ did not accept the user name and password. {}",
                said(&why)
            )));
        };
        let mut state = self.state();
        state.note = match text(session, "SubExp") {
            Some(until) if until.contains("non-subscriber") => {
                "Without an XML subscription it gives only a few details".into()
            }
            _ => String::new(),
        };
        state.session = Some(key.clone());
        Ok(key)
    }

    fn qrz(&self, agent: &Agent, at: &str, call: &str) -> Result<Option<Station>, Trouble> {
        let had = self.state().session.clone();
        let fresh = had.is_none();
        let key = match had {
            Some(key) => key,
            None => self.qrz_login(agent, at)?,
        };
        match self.qrz_station(agent, at, &key, call)? {
            Some(answer) => Ok(answer),
            // The session is over. Start another, once.
            None if !fresh => {
                self.state().session = None;
                let key = self.qrz_login(agent, at)?;
                self.qrz_station(agent, at, &key, call)?
                    .ok_or_else(|| Trouble::Away("QRZ ended the session at once".into()))
            }
            None => Err(Trouble::Away("QRZ ended the session at once".into())),
        }
    }

    /// `None` when the session is over.
    #[allow(clippy::option_option)]
    fn qrz_station(
        &self,
        agent: &Agent,
        at: &str,
        key: &str,
        call: &str,
    ) -> Result<Option<Option<Station>>, Trouble> {
        let answer = qrz_ask(agent, at, &[("s", key), ("callsign", call)])?;
        let session = node(&answer, "Session").unwrap_or_default();
        if let Some(record) = node(&answer, "Callsign") {
            return Ok(Some(qrz_read(record, call)));
        }
        let why = text(session, "Error").unwrap_or_default();
        if why.to_ascii_lowercase().contains("not found") {
            return Ok(Some(None));
        }
        if text(session, "Key").is_none() {
            return Ok(None);
        }
        Err(Trouble::Away(format!("QRZ: {}", said(&why))))
    }
}

const QRZ: &str = "https://xmldata.qrz.com/xml/current/";
const HAMQTH: &str = "https://www.hamqth.com/api/v2";
const CALLOOK: &str = "https://callook.info";

impl Found {
    /// Nothing another source could add.
    fn complete(&self) -> bool {
        let s = &self.station;
        let us = american(home_call(&self.call));
        [&s.name, &s.qth, &s.country, &s.grid]
            .iter()
            .all(|v| !v.is_empty())
            && (!us || (!s.state.is_empty() && !s.county.is_empty()))
    }
}

/// Take each part from the first source that has it. A place is taken from a
/// later source only when it does not contradict the first one: people move,
/// and half of an old address is worse than none.
fn join(call: &str, answers: Vec<(Source, i64, Station)>, log: Option<&HistoryHint>) -> Found {
    let mut found = Found {
        call: call.into(),
        home: call.contains('/'),
        ..Found::default()
    };
    let mut all = answers;
    if let Some(log) = log {
        let part = |v: &Option<String>| v.clone().unwrap_or_default();
        let station = Station {
            name: part(&log.name),
            state: part(&log.state),
            grid: part(&log.grid),
            ..Station::default()
        };
        all.push((Source::Log, 0, station));
    }
    for (source, at, next) in all {
        let mine = &mut found.station;
        let from = &mut found.from;
        let mut used = false;
        let mut take = |name: &'static str, mine: &mut String, theirs: &str| {
            let new = mine.is_empty() && !theirs.is_empty();
            if new {
                *mine = theirs.into();
                from.insert(name, source);
                used = true;
            }
            new
        };
        take("name", &mut mine.name, &next.name);
        take("class", &mut mine.class, &next.class);
        take("qslVia", &mut mine.qsl_via, &next.qsl_via);
        let differ =
            |a: &str, b: &str| !a.is_empty() && !b.is_empty() && !a.eq_ignore_ascii_case(b);
        let square = |g: &str| g.get(..4).unwrap_or_default().to_string();
        let moved = differ(&mine.state, &next.state)
            || differ(&mine.county, &next.county)
            || differ(&square(&mine.grid), &square(&next.grid));
        if !moved {
            take("qth", &mut mine.qth, &next.qth);
            take("state", &mut mine.state, &next.state);
            take("county", &mut mine.county, &next.county);
            if mine.county.is_empty() && mine.counties.is_empty() {
                mine.counties = next.counties;
            }
            take("country", &mut mine.country, &next.country);
            if mine.offset.is_none() {
                mine.offset = next.offset;
            }
            take("iota", &mut mine.iota, &next.iota);
            if take("grid", &mut mine.grid, &next.grid) {
                mine.about = next.about;
                mine.position = next.position;
            }
            if mine.address.is_empty() && !next.address.is_empty() {
                mine.address = next.address;
                from.insert("address", source);
                used = true;
            }
        }
        if !mine.county.is_empty() {
            mine.counties.clear();
        }
        mine.lotw = mine.lotw.or(next.lotw);
        mine.eqsl = mine.eqsl.or(next.eqsl);
        mine.card = mine.card.or(next.card);
        if used && at > 0 && (found.asked_ms == 0 || at < found.asked_ms) {
            found.asked_ms = at;
        }
    }
    found
}

fn away(name: &str, why: String) -> Trouble {
    Trouble::Away(format!("{name} {why}"))
}

fn qrz_ask(agent: &Agent, at: &str, form: &[(&str, &str)]) -> Result<String, Trouble> {
    let sent = agent
        .post(at)
        .config()
        .timeout_global(Some(LONGEST))
        .build()
        .send_form(form.iter().copied());
    let answer = read(sent).map_err(|why| away("QRZ", why))?;
    if answer.status != 200 || !answer.text.contains("<QRZDatabase") {
        return Err(away("QRZ", format!("answered with code {}", answer.status)));
    }
    Ok(answer.text)
}

/// What is inside the first `<name ...>` of a flat XML answer.
fn node<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    loop {
        let start = from + xml[from..].find(&format!("<{name}"))? + name.len() + 1;
        let rest = &xml[start..];
        if rest.starts_with(['>', ' ', '\n', '\r', '\t']) {
            let inner = &rest[rest.find('>')? + 1..];
            return inner.split_once(&format!("</{name}>")).map(|(i, _)| i);
        }
        from = start;
    }
}

fn text(xml: &str, name: &str) -> Option<String> {
    let raw = node(xml, name)?.trim();
    let mut out = String::new();
    let mut rest = raw;
    while let Some((before, after)) = rest.split_once('&') {
        out += before;
        let Some((entity, after)) = after.split_once(';').filter(|(e, _)| e.len() < 9) else {
            out.push('&');
            rest = after;
            continue;
        };
        let number = entity.strip_prefix('#').and_then(|n| {
            n.strip_prefix(['x', 'X'])
                .map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())
        });
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => out.extend(number.and_then(char::from_u32)),
        }
        rest = after;
    }
    out += rest;
    let out = said(&out);
    (!out.is_empty()).then_some(out)
}

/// Hours ahead of UTC as minutes, when they could be somewhere's.
fn minutes(hours: Option<f64>) -> Option<i32> {
    let hours = hours.filter(|h| (-12.0..=14.0).contains(h))?;
    #[allow(clippy::cast_possible_truncation)]
    Some((hours * 60.0).round() as i32)
}

fn position(lat: Option<f64>, lon: Option<f64>) -> String {
    match (lat, lon) {
        (Some(lat), Some(lon))
            if (-90.0..=90.0).contains(&lat)
                && (-180.0..=180.0).contains(&lon)
                && (lat, lon) != (0.0, 0.0) =>
        {
            format!("{lat:.4}, {lon:.4}")
        }
        _ => String::new(),
    }
}

fn qrz_read(record: &str, call: &str) -> Option<Station> {
    let get = |name: &str| text(record, name).unwrap_or_default();
    let yes = |name: &str| match get(name).as_str() {
        "1" | "Y" | "y" => Some(true),
        "0" | "N" | "n" => Some(false),
        _ => None,
    };
    let given = text(record, "fname").or_else(|| text(record, "nickname"));
    let name = [given.unwrap_or_default(), get("name")].join(" ");
    // The call a station had before, or an alias, leads to today's record.
    // The name is right, but the place is of the other call.
    if !get("call").eq_ignore_ascii_case(call) {
        return Some(Station {
            name: name.trim().into(),
            ..Station::default()
        });
    }
    let place = get("addr2");
    let (state, country) = (get("state"), get("land"));
    let last = [place.clone(), state.clone(), get("zip")]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let us = american(call);
    // The middle of a country, a state or nothing is no place to log.
    let geoloc = get("geoloc");
    let known = matches!(geoloc.as_str(), "user" | "grid" | "geocode" | "zip");
    Some(Station {
        counties: Vec::new(),
        name: name.trim().into(),
        qth: place,
        state: if us { state } else { String::new() },
        county: if us { get("county") } else { String::new() },
        country,
        grid: if known { get("grid") } else { String::new() },
        about: matches!(geoloc.as_str(), "geocode" | "zip"),
        iota: get("iota"),
        address: [
            get("attn"),
            name.trim().into(),
            get("addr1"),
            last,
            get("country"),
        ]
        .into_iter()
        .filter(|l| !l.is_empty())
        .collect(),
        class: get("class"),
        qsl_via: get("qslmgr"),
        lotw: yes("lotw"),
        eqsl: yes("eqsl"),
        card: yes("mqsl"),
        offset: minutes(get("GMTOffset").parse().ok()),
        position: if known {
            position(get("lat").parse().ok(), get("lon").parse().ok())
        } else {
            String::new()
        },
    })
}

fn get(agent: &Agent, at: String, token: Option<&str>) -> Result<Answer, String> {
    let mut request = agent.get(at).config().timeout_global(Some(LONGEST)).build();
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    read(request.call())
}

fn word(value: &Value, path: &str) -> String {
    match value.pointer(path) {
        Some(Value::String(s)) => said(s),
        _ => String::new(),
    }
}

fn hamqth(agent: &Agent, at: &str, key: &str, call: &str) -> Result<Option<Station>, Trouble> {
    let answer = get(
        agent,
        format!("{at}/callbook/{call}?app=FathomLogger"),
        Some(key),
    )
    .map_err(|why| away("HamQTH", why))?;
    match answer.status {
        200 => {}
        404 => return Ok(None),
        401 => {
            return Err(Trouble::Account(
                "HamQTH does not accept the API key. Create a new one there".into(),
            ))
        }
        429 => return Err(away("HamQTH", "takes no more for now".into())),
        code => return Err(away("HamQTH", format!("answered with code {code}"))),
    }
    let v: Value = serde_json::from_str(&answer.text).unwrap_or_default();
    let named = word(&v, "/callsign");
    if named.is_empty() {
        return Err(away(
            "HamQTH",
            "gave an answer this app does not know".into(),
        ));
    }
    let name = match word(&v, "/name") {
        full if full.is_empty() => word(&v, "/nick"),
        full => full,
    };
    if !named.eq_ignore_ascii_case(call) {
        return Ok(Some(Station {
            name,
            ..Station::default()
        }));
    }
    let mut address = vec![word(&v, "/address/name")];
    if let Some(street) = v.pointer("/address/street").and_then(Value::as_array) {
        address.extend(street.iter().filter_map(Value::as_str).map(said));
    }
    let city = [word(&v, "/address/city"), word(&v, "/address/zip")].join(" ");
    address.push(city.trim().into());
    address.push(word(&v, "/address/country"));
    address.retain(|l| !l.is_empty());
    let yes = |path: &str| v.pointer(path).and_then(Value::as_bool);
    let card = match (yes("/qsl/bureau"), yes("/qsl/direct")) {
        (None, None) => None,
        (a, b) => Some(a == Some(true) || b == Some(true)),
    };
    Ok(Some(Station {
        counties: Vec::new(),
        name,
        qth: word(&v, "/qth"),
        state: word(&v, "/region/usState"),
        county: word(&v, "/region/usCounty"),
        country: word(&v, "/country"),
        grid: word(&v, "/location/grid"),
        // The guide does not say where it comes from.
        about: true,
        iota: word(&v, "/iota"),
        address,
        class: String::new(),
        qsl_via: word(&v, "/qsl/via"),
        lotw: yes("/qsl/lotw"),
        eqsl: yes("/qsl/eqsl"),
        card,
        offset: minutes(v.pointer("/utcOffset").and_then(Value::as_f64)),
        position: position(
            v.pointer("/location/lat").and_then(Value::as_f64),
            v.pointer("/location/lon").and_then(Value::as_f64),
        ),
    }))
}

fn callook(agent: &Agent, at: &str, call: &str) -> Result<Option<Station>, Trouble> {
    let answer =
        get(agent, format!("{at}/{call}/json"), None).map_err(|why| away("Callook", why))?;
    if answer.status != 200 {
        return Err(away(
            "Callook",
            format!("answered with code {}", answer.status),
        ));
    }
    let v: Value = serde_json::from_str(&answer.text).unwrap_or_default();
    match word(&v, "/status").as_str() {
        "VALID" => {}
        "INVALID" => return Ok(None),
        "UPDATING" => return Err(away("Callook", "is being updated".into())),
        _ => {
            return Err(away(
                "Callook",
                "gave an answer this app does not know".into(),
            ))
        }
    }
    // For a call nobody holds it names whoever held it last.
    if !word(&v, "/current/callsign").eq_ignore_ascii_case(call) {
        return Ok(None);
    }
    let name = word(&v, "/name");
    let name = match name.split_once(", ") {
        Some((last, first)) if word(&v, "/type") == "PERSON" => format!("{first} {last}"),
        _ => name,
    };
    // `NEWINGTON, CT 06111`
    let line = word(&v, "/address/line2");
    let (town, rest) = line.split_once(", ").unwrap_or((&line, ""));
    let state = rest.split(' ').next().unwrap_or_default();
    Ok(Some(Station {
        address: [name.clone(), word(&v, "/address/line1"), line.clone()]
            .into_iter()
            .filter(|l| !l.is_empty())
            .collect(),
        name,
        qth: town.into(),
        state: state.into(),
        country: "United States".into(),
        grid: word(&v, "/location/gridsquare"),
        about: true,
        class: word(&v, "/current/operClass"),
        position: position(
            word(&v, "/location/latitude").parse().ok(),
            word(&v, "/location/longitude").parse().ok(),
        ),
        ..Station::default()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tests::service;
    use fathomlogger_core::{UtcDate, UtcTime};
    use serde_json::json;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-look-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn lookups(dir: &Path, on: &[Source]) -> Lookups {
        let l = Lookups::open(&dir.join("log.sqlite"), Arc::default());
        l.choose(Settings {
            on: on.to_vec(),
            fill: true,
            fill_grid: true,
            ..Settings::default()
        })
        .unwrap();
        l
    }

    fn home() -> Station {
        Station {
            name: "AVERY EXAMPLE".into(),
            qth: "SPRINGFIELD".into(),
            state: "MA".into(),
            country: "United States".into(),
            grid: "FN32aa".into(),
            about: true,
            ..Station::default()
        }
    }

    fn qso(call: &str) -> Qso {
        Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20261220").unwrap(),
            UtcTime::parse_adif("1300").unwrap(),
        )
    }

    const RECORD: &str = "<call>K1ABC</call><fname>AVERY</fname><name>EXAMPLE &amp; CO</name><addr1>1 EXAMPLE ST</addr1><addr2>SPRINGFIELD</addr2><state>MA</state><zip>00000</zip><country>United States</country><land>United States</land><grid>FN32aa</grid><county>Hampden</county><geoloc>user</geoloc><lat>42.1</lat><lon>-72.6</lon><GMTOffset>-5</GMTOffset><lotw>1</lotw><eqsl>0</eqsl>";

    #[test]
    fn qrz_logs_in_once_and_again_when_the_session_ends() {
        let dir = scratch("qrz");
        let l = lookups(&dir, &[Source::Qrz]);
        let db = |inner: &str| {
            format!("<?xml version=\"1.0\" ?>\n<QRZDatabase version=\"1.34\">{inner}</QRZDatabase>")
        };
        let session = |inner: &str| format!("<Session>{inner}</Session>");
        let login = db(&session("<Key>abc</Key><SubExp>non-subscriber</SubExp>"));
        let one = db(&format!(
            "<Callsign>{RECORD}</Callsign>{}",
            session("<Key>abc</Key>")
        ));
        let none = db(&session("<Error>Not found: K1ABD</Error><Key>abc</Key>"));
        let over = db(&session("<Error>Session Timeout</Error>"));
        let wrong = db(&session("<Error>Username/password incorrect</Error>"));
        let (at, handle) = service(&[
            (200, &login),
            (200, &one),
            (200, &none),
            (200, &over),
            (200, &wrong),
        ]);
        let agent = crate::services::build(false);
        let key = l.qrz_session(&agent, &at, "someone", "pw&1").unwrap();
        assert!(l.settings().note.contains("only a few details"));
        let got = l
            .qrz_station(&agent, &at, &key, "K1ABC")
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(got.name, "AVERY EXAMPLE & CO");
        assert_eq!(
            (got.state.as_str(), got.county.as_str(), got.grid.as_str()),
            ("MA", "Hampden", "FN32aa")
        );
        assert_eq!(
            (got.offset, got.position.as_str()),
            (Some(-300), "42.1000, -72.6000")
        );
        assert_eq!(
            (got.lotw, got.eqsl, got.card),
            (Some(true), Some(false), None)
        );
        assert_eq!(
            l.qrz_station(&agent, &at, &key, "K1ABD").unwrap(),
            Some(None)
        );
        assert_eq!(
            l.qrz_station(&agent, &at, &key, "K1ABD").unwrap(),
            None,
            "over"
        );
        assert!(matches!(
            l.qrz_session(&agent, &at, "someone", "x"),
            Err(Trouble::Account(_))
        ));
        let asked = handle.join().unwrap();
        assert!(asked[0].0.starts_with("POST ") && !asked[0].0.contains("pw"));
        assert!(asked[0].1.contains("password=pw%261"));
        assert_eq!(asked[1].1, "s=abc&callsign=K1ABC");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_middle_of_a_country_is_no_grid_and_an_old_call_is_no_place() {
        for (geoloc, grid) in [
            ("user", "FN32aa"),
            ("zip", "FN32aa"),
            ("state", ""),
            ("dxcc", ""),
            ("none", ""),
        ] {
            let record = RECORD.replace(">user<", &format!(">{geoloc}<"));
            assert_eq!(qrz_read(&record, "K1ABC").unwrap().grid, grid, "{geoloc}");
        }
        let other = qrz_read(RECORD, "K1ABD").unwrap();
        assert_eq!(
            (
                other.name.is_empty(),
                other.qth.as_str(),
                other.grid.as_str()
            ),
            (false, "", "")
        );
    }

    #[test]
    fn hamqth_and_callook_answers_are_read() {
        let body = json!({
            "callsign": "K1ABC", "nick": "Avery", "name": "Avery Example", "qth": "Springfield",
            "country": "United States", "location": {"grid": "FN32AA"},
            "address": {"name": "Avery Example", "street": ["1 Example St"], "city": "Springfield", "zip": "00000", "country": null},
            "region": {"usState": "MA", "usCounty": "Hampden"},
            "qsl": {"via": null, "bureau": false, "direct": true, "lotw": null, "eqsl": true}
        })
        .to_string();
        let (at, handle) = service(&[
            (200, &body),
            (404, "{}"),
            (401, "{}"),
            (429, "{}"),
            (200, "{}"),
        ]);
        let agent = crate::services::build(false);
        let got = hamqth(&agent, &at, "hqk_x", "K1ABC").unwrap().unwrap();
        assert_eq!(
            (got.name.as_str(), got.county.as_str()),
            ("Avery Example", "Hampden")
        );
        assert_eq!(
            got.address,
            ["Avery Example", "1 Example St", "Springfield 00000"]
        );
        assert_eq!(
            (got.card, got.lotw, got.eqsl),
            (Some(true), None, Some(true))
        );
        assert_eq!(hamqth(&agent, &at, "k", "K1ABC"), Ok(None));
        assert!(matches!(
            hamqth(&agent, &at, "k", "K1ABC"),
            Err(Trouble::Account(_))
        ));
        assert!(matches!(
            hamqth(&agent, &at, "k", "K1ABC"),
            Err(Trouble::Away(_))
        ));
        assert!(matches!(
            hamqth(&agent, &at, "k", "K1ABC"),
            Err(Trouble::Away(_))
        ));
        assert!(handle.join().unwrap()[0].0.contains("Bearer hqk_x"));

        let fcc = |current: &str, status: &str| {
            json!({
                "status": status, "type": "PERSON", "current": {"callsign": current, "operClass": "EXTRA"},
                "name": "EXAMPLE, AVERY B", "address": {"line1": "1 EXAMPLE ST", "line2": "SPRINGFIELD, MA 00000"},
                "location": {"gridsquare": "FN32aa"}
            })
            .to_string()
        };
        let bodies = [
            fcc("K1ABC", "VALID"),
            fcc("K1ABD", "VALID"),
            fcc("", "INVALID"),
            fcc("", "UPDATING"),
        ];
        let (at, handle) = service(&bodies.each_ref().map(|b| (200, b.as_str())));
        let ask = || callook(&agent, &at, "K1ABC");
        let got = ask().unwrap().unwrap();
        assert_eq!(
            (got.name.as_str(), got.qth.as_str(), got.state.as_str()),
            ("AVERY B EXAMPLE", "SPRINGFIELD", "MA")
        );
        assert_eq!(ask(), Ok(None), "somebody else's call now");
        assert_eq!(ask(), Ok(None));
        assert!(matches!(ask(), Err(Trouble::Away(_))));
        assert!(handle.join().unwrap()[0].0.starts_with("GET /K1ABC/json "));
    }

    #[test]
    fn a_home_county_is_the_lookup_s_or_else_all_the_address_could_be_in() {
        let listed = Station {
            counties: vec!["Hampden".into(), "Hampshire".into()],
            grid: String::new(),
            ..home()
        };
        let found = join("K1ABC", vec![(Source::Lists, 5, listed.clone())], None);
        assert_eq!(found.station.counties.len(), 2);
        let asked = Station {
            county: "Hampden".into(),
            ..home()
        };
        let both = vec![(Source::Qrz, 9, asked), (Source::Lists, 5, listed)];
        let found = join("K1ABC", both, None);
        assert_eq!(found.station.county, "Hampden");
        assert!(found.station.counties.is_empty());
    }

    #[test]
    fn another_app_gets_a_name_a_place_and_a_grid_and_no_more() {
        let ask = |call: &str| LookupRequest {
            request_id: "1".into(),
            call: call.into(),
        };
        let online = Station {
            name: "Example Name".into(),
            qth: "Example\nTown".into(),
            address: vec!["1 Example Street".into()],
            position: "41.7000, -72.6000".into(),
            ..Station::default()
        };
        let log = HistoryHint {
            state: Some("CT".into()),
            grid: Some("FN31".into()),
            ..HistoryHint::default()
        };
        let known = |call: &str| join(call, vec![(Source::Qrz, 5, online.clone())], Some(&log));
        let answer = known("K1ABC").answer(&ask("K1ABC"));
        assert_eq!(answer.invalid(), None);
        assert_eq!(
            [&answer.name, &answer.place, &answer.grid, &answer.source],
            ["Example Name", "Example Town, CT", "FN31", "QRZ, your log"]
        );
        let text = serde_json::to_string(&answer).unwrap();
        assert!(!text.contains("Street") && !text.contains("41.7"));
        // Away from home, only the name is still true.
        let away = known("K1ABC/P").answer(&ask("K1ABC/P"));
        assert_eq!([&away.place, &away.grid], ["", ""]);
        assert_eq!(away.source, "QRZ");
        let mut none = join("K1ABD", vec![], None);
        assert!(none.answer(&ask("K1ABD")).problem.contains("K1ABD"));
        none.problems = vec!["QRZ did not answer".into()];
        assert_eq!(none.answer(&ask("K1ABD")).problem, "QRZ did not answer");
    }

    #[test]
    fn online_answers_come_first_and_the_log_fills_in() {
        let log = HistoryHint {
            call: "K1ABC".into(),
            name: Some("Old Name".into()),
            state: Some("CT".into()),
            grid: Some("FN31".into()),
            ..HistoryHint::default()
        };
        // Alone, the log is what there is.
        let found = join("K1ABC", vec![], Some(&log));
        assert_eq!(
            (found.station.name.as_str(), found.station.state.as_str()),
            ("Old Name", "CT")
        );
        // The station moved: nothing of the old place is mixed in.
        let there = Station {
            grid: String::new(),
            ..home()
        };
        let found = join("K1ABC", vec![(Source::Qrz, 5, there)], Some(&log));
        assert_eq!(
            (
                found.station.name.as_str(),
                found.station.state.as_str(),
                found.station.grid.as_str()
            ),
            ("AVERY EXAMPLE", "MA", "")
        );
        // A second source adds what the first left out.
        let bare = Station {
            name: "AVERY".into(),
            state: "MA".into(),
            ..Station::default()
        };
        let found = join(
            "K1ABC",
            vec![(Source::Qrz, 9, bare), (Source::Callook, 7, home())],
            None,
        );
        assert_eq!(found.station.name, "AVERY");
        assert_eq!(
            (found.from["name"], found.from["grid"], found.asked_ms),
            (Source::Qrz, Source::Callook, 7)
        );
    }

    #[test]
    fn each_source_is_asked_once_and_rests_when_it_is_away() {
        let dir = scratch("once");
        let l = lookups(&dir, &[Source::Qrz, Source::Hamqth, Source::Callook]);
        let asked = std::cell::RefCell::new(Vec::new());
        let ask = |source: Source, call: &str| {
            asked.borrow_mut().push((source, call.to_string()));
            match source {
                Source::Qrz => Err(Trouble::Account("wrong password".into())),
                Source::Hamqth => Ok(None),
                _ => Ok(Some(home())),
            }
        };
        let now = 1_800_000_000_000;
        let count = || std::mem::take(&mut *asked.borrow_mut()).len();
        let look = |l: &Lookups, call: &str, again: bool, at: i64| {
            l.look_up_by(call, None, again, at, ask).unwrap()
        };
        let found = look(&l, "k1abc", false, now);
        assert_eq!(
            (found.station.state.as_str(), found.problems.len(), count()),
            ("MA", 1, 3)
        );
        // Known now, and the wrong password is not tried again.
        look(&l, "K1ABC", false, now + 1);
        assert_eq!(count(), 0);
        look(&l, "K1ABC", true, now + 2);
        assert_eq!(count(), 2);
        // A portable is looked up at home and keeps only the name.
        look(&l, "VE3/K1ABC/P", false, now + 3);
        assert_eq!(count(), 0);
        // Callook knows only American calls.
        look(&l, "VE3ABC", false, now);
        assert_eq!(count(), 1);
        look(&l, "VE3ABC", false, now + UNKNOWN_MS);
        assert_eq!(count(), 1, "asked again the next day");

        // The answers are still there after a restart, and a bad line is not.
        std::fs::OpenOptions::new()
            .append(true)
            .open(&l.cache)
            .unwrap()
            .write_all(b"{half")
            .unwrap();
        let l = Lookups::open(&dir.join("log.sqlite"), Arc::default());
        assert_eq!(l.known("K1ABC", None).unwrap().station.state, "MA");
        l.clear().unwrap();
        assert!(l.known("K1ABC", None).is_none() && !l.cache.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_contact_is_filled_in_only_where_it_is_blank_and_the_station_is_at_home() {
        let dir = scratch("fill");
        let l = lookups(&dir, &[Source::Callook]);
        l.look_up_by("K1ABC", None, false, 5, |_, _| {
            Ok(Some(Station {
                county: "Hampden".into(),
                ..home()
            }))
        })
        .unwrap();
        let grid = |q: &Qso| q.grid.as_ref().map(|g| g.as_str().to_string());

        let mut one = qso("K1ABC");
        l.fill(&mut one, None, true);
        assert_eq!(
            (one.name.as_deref(), one.state.as_deref(), grid(&one)),
            (Some("AVERY EXAMPLE"), Some("MA"), Some("FN32".into()))
        );
        assert_eq!(one.adif_value("CNTY"), Some("MA,Hampden"));
        assert_eq!(
            one.adif_value("APP_FATHOMLOGGER_LOOKUP"),
            Some("NAME:callook,QTH:callook,STATE:callook,CNTY:callook,GRIDSQUARE:callook")
        );

        // What was sent on the air stays, and nothing contradicts it.
        let mut sent = qso("K1ABC");
        sent.state = Some("CT".into());
        sent.name = Some("Avery".into());
        l.fill(&mut sent, None, true);
        assert_eq!(
            (sent.name.as_deref(), sent.state.as_deref(), grid(&sent)),
            (Some("Avery"), Some("CT"), None)
        );
        assert_eq!(sent.adif_value("CNTY"), None);

        for (call, there) in [("K1ABC/P", true), ("K1ABC", false)] {
            let mut away = qso(call);
            l.fill(&mut away, None, there);
            assert!(away.name.is_some());
            assert_eq!(
                (away.state.as_deref(), grid(&away), away.adif_value("QTH")),
                (None, None, None)
            );
        }

        // From the log only the name is used.
        let before = HistoryHint {
            name: Some("Blair".into()),
            state: Some("CT".into()),
            grid: Some("FN31".into()),
            ..HistoryHint::default()
        };
        let mut old = qso("K1ABD");
        l.fill(&mut old, Some(&before), true);
        assert_eq!(
            (old.name.as_deref(), old.state.as_deref(), grid(&old)),
            (Some("Blair"), None, None)
        );

        l.choose(Settings {
            on: vec![Source::Callook],
            ..Settings::default()
        })
        .unwrap();
        let mut off = qso("K1ABC");
        l.fill(&mut off, None, true);
        assert_eq!(off.name, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_source_starts_off_and_no_password_is_in_the_file() {
        keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
        let dir = scratch("settings");
        let l = Lookups::open(&dir.join("log.sqlite"), Arc::default());
        let now = l.settings().settings;
        assert!(now.on.is_empty() && !now.fill && !now.fill_grid);
        let none =
            |_: Source, _: &str| -> Result<Option<Station>, Trouble> { panic!("nothing is on") };
        l.look_up_by("K1ABC", None, true, 5, none).unwrap();
        assert!(l.set_account(Source::Qrz, "", "x").is_err());
        assert!(l.set_account(Source::Callook, "a", "x").is_err());
        l.set_account(Source::Qrz, "someone", "hidden-1").unwrap();
        l.set_account(Source::Hamqth, "", "hqk_hidden").unwrap();
        l.choose(Settings {
            order: vec![Source::Hamqth, Source::Log, Source::Hamqth],
            fill_grid: true,
            ..Settings::default()
        })
        .unwrap();
        let text = std::fs::read_to_string(&l.file).unwrap();
        assert!(text.contains("someone") && !text.contains("hidden"));
        let now = Lookups::open(&dir.join("log.sqlite"), Arc::default())
            .settings()
            .settings;
        assert_eq!(now.order, [Source::Hamqth, Source::Qrz, Source::Callook]);
        assert_eq!(
            (now.saved.len(), now.fill_grid),
            (2, false),
            "no grid without the rest"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_home_is_a_state_in_the_us_and_a_grid_anywhere_but_never_for_a_portable_call() {
        let dir = scratch("where");
        let l = lookups(&dir, &[Source::Hamqth]);
        for call in ["K1ABC", "VE3ABC"] {
            l.look_up_by(call, None, false, 5, |_, _| {
                Ok(Some(Station {
                    county: "Hampden".into(),
                    ..home()
                }))
            })
            .unwrap();
        }
        let us = l.home("K1ABC").unwrap();
        assert_eq!(us.state.as_deref(), Some("MA"));
        assert_eq!(us.counties, ["MA,Hampden"]);
        assert_eq!(us.grid, Grid::parse("FN32aa").ok());
        let other = l.home("VE3ABC").unwrap();
        assert_eq!((other.state, other.counties.len()), (None, 0));
        assert_eq!(other.grid, Grid::parse("FN32aa").ok());
        assert_eq!((l.home("K1ABC/4"), l.home("K1ABD")), (None, None));
    }

    #[test]
    fn a_portable_call_leads_home() {
        for (call, home) in [
            ("K1ABC", "K1ABC"),
            ("K1ABC/P", "K1ABC"),
            ("VE3/K1ABC", "K1ABC"),
            ("K1ABC/4", "K1ABC"),
            ("KH6/N0CALL/M", "N0CALL"),
        ] {
            assert_eq!(home_call(call), home);
        }
        assert!(
            american("AA1ABC") && american("N0CALL") && !american("VE3ABC") && !american("AP2ABC")
        );
    }
}
