// SPDX-License-Identifier: GPL-2.0-or-later

//! The operator's own rules: an antenna and a power for a band and mode, and
//! limits for the meters of the radio.
//!
//! A rule never transmits, and there is no way to write one that does. It
//! chooses an antenna socket, sets the power, or stops transmitting. While it
//! has work to do on the antenna, every key waits, and one that comes before
//! the right antenna is chosen is refused.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use fathom_ipc::RadioMeters;
use fathom_rig::ptt::Ptt;
use serde::{Deserialize, Serialize};

use crate::amplifier;
use crate::radio::Radio;
use crate::radios::band_named;

const MOST: usize = 40;
const LONGEST_NAME: usize = 32;
/// How long a key waits for the antenna to be chosen and the amplifier to
/// follow. The switch gives a key up after two seconds, and one that succeeds
/// after that would go out late.
const PATIENCE: Duration = Duration::from_millis(1500);
/// What failed is tried again after this long.
const AGAIN: Duration = Duration::from_secs(2);
/// One reading over the limit can be a slip of the line.
const READINGS: u8 = 2;

/// What the operator wrote. A list of them is asked from the top.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    pub on: bool,
    pub when: When,
    pub then: Then,
}

/// What a rule waits for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, tag = "is", rename_all = "snake_case")]
pub enum When {
    /// The dial comes to one of these bands, in one of these modes. An empty
    /// list is any of them.
    Dial {
        #[serde(default)]
        bands: Vec<String>,
        #[serde(default)]
        modes: Vec<Kind>,
    },
    /// A meter goes past a limit.
    Meter {
        meter: Meter,
        /// Above it, or below it.
        above: bool,
        limit: f64,
    },
}

/// Modes that need the same of a station.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Cw,
    Ssb,
    Data,
    Am,
    Fm,
}

impl Kind {
    fn of(mode: &str) -> Option<Self> {
        let mode = mode.to_ascii_uppercase();
        let has = |part: &str| mode.contains(part);
        Some(if has("PKT") || has("RTTY") || has("DATA") || has("-D") {
            Self::Data
        } else if has("CW") {
            Self::Cw
        } else if has("SB") {
            Self::Ssb
        } else if has("FM") {
            Self::Fm
        } else if has("AM") {
            Self::Am
        } else {
            return None;
        })
    }
}

/// A meter of the radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Meter {
    /// Only while the station transmits.
    Swr,
    /// In watts, only while the station transmits.
    Power,
    Volts,
    /// In degrees Celsius.
    Temperature,
}

impl Meter {
    pub(crate) const ALL: [Self; 4] = [Self::Swr, Self::Power, Self::Volts, Self::Temperature];

    /// Whether it says something only during a transmission.
    pub(crate) fn needs_key(self) -> bool {
        matches!(self, Self::Swr | Self::Power)
    }

    pub(crate) fn of(self, m: &RadioMeters) -> Option<f64> {
        match self {
            Self::Swr => m.swr_hundredths.map(|v| f64::from(v) / 100.0),
            Self::Power => m.power_w.map(f64::from),
            Self::Volts => m.supply_mv.map(|v| f64::from(v) / 1000.0),
            Self::Temperature => m.temperature_c.map(f64::from),
        }
    }

    fn say(self, value: f64) -> String {
        match self {
            Self::Swr => format!("the SWR was {value:.1}"),
            Self::Power => format!("the power was {value:.0} W"),
            Self::Volts => format!("the supply was {value:.1} V"),
            Self::Temperature => format!("the radio was at {value:.0} °C"),
        }
    }

    fn fits(self, limit: f64) -> bool {
        match self {
            Self::Swr => (1.0..=99.0).contains(&limit),
            Self::Power => (1.0..=10_000.0).contains(&limit),
            Self::Volts => (1.0..=60.0).contains(&limit),
            Self::Temperature => (-40.0..=150.0).contains(&limit),
        }
    }
}

/// What a rule does. Nothing in here transmits.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Then {
    /// The antenna of this name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antenna: Option<String>,
    /// Percent of the most that the radio gives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<u8>,
    /// Stop transmitting, until the operator allows it again.
    pub stop: bool,
}

impl Rule {
    fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty()
            || name.chars().count() > LONGEST_NAME
            || name.chars().any(char::is_control)
        {
            return Err(format!("a name has 1 to {LONGEST_NAME} letters"));
        }
        let Then {
            antenna,
            power,
            stop,
        } = &self.then;
        if power.is_some_and(|p| p > 100) {
            return Err("the power is a part of 100".into());
        }
        match &self.when {
            When::Dial { bands, .. } => {
                if let Some(bad) = bands.iter().find(|b| !crate::radios::is_band(b)) {
                    return Err(format!("{bad} is not a band"));
                }
                if antenna.is_none() && power.is_none() && !stop {
                    return Err("choose what the rule does".into());
                }
            }
            When::Meter { meter, limit, .. } => {
                if !meter.fits(*limit) {
                    return Err("that limit makes no sense".into());
                }
                // Neither can be changed while the radio transmits.
                if antenna.is_some() || power.is_some() {
                    return Err("a rule for a meter can only stop or tell".into());
                }
            }
        }
        Ok(())
    }

    fn fits(&self, band: Option<&str>, mode: Option<Kind>) -> bool {
        let When::Dial { bands, modes } = &self.when else {
            return false;
        };
        self.on
            && (bands.is_empty() || band.is_some_and(|b| bands.iter().any(|x| x == b)))
            && (modes.is_empty() || mode.is_some_and(|m| modes.contains(&m)))
    }
}

/// `rules.json` beside the setups, with the radio's name in it when it has one.
#[must_use]
pub fn file_beside(setups: &Path, radio: &str) -> PathBuf {
    if radio.is_empty() {
        setups.with_file_name("rules.json")
    } else {
        crate::setups::beside(setups, "rules", radio, "json")
    }
}

fn read(file: &Path) -> Result<Vec<Rule>, String> {
    let problem = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    let rules: Vec<Rule> = match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| problem(&e))?,
        Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(problem(&e)),
    };
    rules
        .iter()
        .try_for_each(Rule::check)
        .map_err(|e| problem(&e))?;
    Ok(rules)
}

fn write(file: &Path, rules: &[Rule]) -> Result<(), String> {
    let problem = |e: io::Error| format!("{}: {e}", file.display());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(problem)?;
    }
    let text = serde_json::to_string_pretty(rules).map_err(|e| e.to_string())?;
    // Beside it first, so a failed write leaves the old one whole.
    let partial = file.with_extension("partial");
    std::fs::write(&partial, text + "\n").map_err(problem)?;
    std::fs::rename(&partial, file).map_err(problem)
}

/// What the panel changes. Each answer is the list.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, tag = "do", rename_all = "snake_case")]
pub(crate) enum Change {
    List,
    /// Add one, or put it in the place of the one named `was`.
    Keep {
        rule: Rule,
        was: Option<String>,
    },
    Switch {
        name: String,
        on: bool,
    },
    Remove {
        name: String,
    },
    /// Ask it before the one above.
    Up {
        name: String,
    },
}

/// A rule as the panel shows it.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Shown {
    #[serde(flatten)]
    rule: Rule,
    /// Why it does not do its work now.
    #[serde(skip_serializing_if = "String::is_empty")]
    problem: String,
}

/// What a rule did, for the operator to read.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Fired {
    pub(crate) said: String,
    /// Transmitting is to stop.
    pub(crate) stop: bool,
}

/// What was last wanted: by which rule, on which band.
type Wanted = Option<(String, Option<&'static str>)>;

#[derive(Default)]
struct State {
    rules: Vec<Rule>,
    /// The dial moved, and no rule has looked at it yet.
    unseen: bool,
    keyed: bool,
    antenna: Wanted,
    power: Wanted,
    stopped: Wanted,
    /// The antenna is not the one that a rule wants.
    blocked: Option<String>,
    again: Option<Instant>,
    /// What went wrong with a rule, by its name.
    problems: Vec<(String, String)>,
    /// How often in a row each meter rule was past its limit.
    past: Vec<(String, u8)>,
}

impl State {
    fn problem(&mut self, rule: &str, problem: Option<String>) {
        self.problems.retain(|(name, _)| name != rule);
        if let Some(problem) = problem {
            self.problems.push((rule.into(), problem));
        }
    }

    /// Look at everything anew.
    fn afresh(&mut self) {
        self.antenna = None;
        self.power = None;
        self.stopped = None;
        self.blocked = None;
        self.again = None;
        self.problems.clear();
        self.past.clear();
        self.unseen = true;
    }

    fn by_dial(&self) -> bool {
        self.rules
            .iter()
            .any(|r| r.on && matches!(r.when, When::Dial { .. }))
    }
}

/// The rules of one station, shared by its threads.
pub(crate) struct Rules {
    /// It has to be on the radio's band before a key.
    amplifier: Option<amplifier::Board>,
    file: Option<PathBuf>,
    /// Held while an antenna is switched, and while a key goes down.
    state: Mutex<State>,
    seen: Condvar,
}

impl Rules {
    /// # Errors
    ///
    /// The file is there and cannot be read. Without its limits a station
    /// must not start as if there were none.
    pub(crate) fn open(
        file: Option<PathBuf>,
        amplifier: Option<amplifier::Board>,
    ) -> io::Result<Arc<Self>> {
        let rules = file.as_deref().map_or_else(|| Ok(Vec::new()), read);
        let mut state = State {
            rules: rules.map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?,
            ..State::default()
        };
        state.afresh();
        Ok(Arc::new(Self {
            amplifier,
            file,
            state: Mutex::new(state),
            seen: Condvar::new(),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn change(&self, change: Change) -> Result<Vec<Shown>, String> {
        let mut state = self.lock();
        let mut rules = state.rules.clone();
        let find = |rules: &[Rule], name: &str| {
            let at = rules.iter().position(|r| r.name == name);
            at.ok_or_else(|| "there is no rule of that name any more".to_string())
        };
        match change {
            Change::List => return Ok(shown(&state)),
            Change::Keep { mut rule, was } => {
                rule.name = rule.name.trim().into();
                rule.check()?;
                let at = was.map(|was| find(&rules, &was)).transpose()?;
                let twin = rules.iter().position(|r| r.name == rule.name);
                if twin.is_some() && twin != at {
                    return Err("there is a rule of that name".into());
                }
                match at {
                    Some(at) => rules[at] = rule,
                    None => rules.push(rule),
                }
            }
            Change::Switch { name, on } => {
                let at = find(&rules, &name)?;
                rules[at].on = on;
            }
            Change::Remove { name } => {
                let at = find(&rules, &name)?;
                rules.remove(at);
            }
            Change::Up { name } => {
                let at = find(&rules, &name)?;
                if at > 0 {
                    rules.swap(at, at - 1);
                }
            }
        }
        if rules.len() > MOST {
            return Err(format!("at most {MOST} are kept. Remove one first"));
        }
        write(self.file.as_deref().ok_or("no rules are kept")?, &rules)?;
        state.rules = rules;
        state.afresh();
        Ok(shown(&state))
    }

    pub(crate) fn shown(&self) -> Vec<Shown> {
        shown(&self.lock())
    }

    fn by_dial(&self, state: &State) -> bool {
        self.amplifier.is_some() || state.by_dial()
    }

    /// The dial is about to move. A key waits until the rules looked at it.
    pub(crate) fn moving(&self) {
        let mut state = self.lock();
        state.unseen = self.by_dial(&state);
    }

    /// The radio went away. Whatever comes back may have another antenna.
    pub(crate) fn forget(&self) {
        self.lock().afresh();
    }

    /// Do what the rules want for where the dial is now.
    pub(crate) fn work(&self, radio: &Mutex<Radio>) -> Vec<Fired> {
        let mut state = self.lock();
        let mut fired = Vec::new();
        if state.keyed || !self.by_dial(&state) {
            if !state.keyed {
                state.unseen = false;
                state.blocked = None;
                self.seen.notify_all();
            }
            return fired;
        }
        if !state.unseen && state.again.is_some_and(|at| Instant::now() < at) {
            return fired;
        }
        state.again = None;
        let mut radio = radio.lock().unwrap_or_else(PoisonError::into_inner);
        let now = radio.snapshot();
        if now.freq_hz == 0 {
            return fired;
        }
        if let Some(amplifier) = &self.amplifier {
            amplifier.follow(now.freq_hz);
        }
        let band = band_named(now.freq_hz);
        let kind = Kind::of(&now.mode);
        let wanted = |has: fn(&Then) -> bool| {
            let mut fitting = state.rules.iter().filter(|r| r.fits(band, kind));
            fitting.find(|r| has(&r.then)).cloned()
        };
        let antenna = wanted(|t| t.antenna.is_some());
        let power = wanted(|t| t.power.is_some());
        let stop = wanted(|t| t.stop);
        let mark = |rule: &Option<Rule>| rule.as_ref().map(|r| (r.name.clone(), band));

        if state.antenna != mark(&antenna) || state.blocked.is_some() {
            state.blocked = None;
            if let Some((rule, name)) = antenna
                .as_ref()
                .and_then(|r| Some((r, r.then.antenna.as_ref()?)))
            {
                match radio.set_antenna(name) {
                    Ok(_) => {
                        state.problem(&rule.name, None);
                        fired.push(Fired {
                            said: format!("{}: antenna {name}", rule.name),
                            stop: false,
                        });
                    }
                    Err(why) => {
                        let text = format!("the antenna {name} is not chosen: {why}");
                        state.blocked = Some(format!("rule {}: {text}", rule.name));
                        state.problem(&rule.name, Some(text));
                        state.again = Some(Instant::now() + AGAIN);
                    }
                }
            }
            state.antenna = mark(&antenna);
        }
        if state.power != mark(&power) {
            state.power = mark(&power);
            if let Some((rule, percent)) = power.as_ref().and_then(|r| Some((r, r.then.power?))) {
                match radio.power(Some(percent)) {
                    Ok(got) => {
                        state.problem(&rule.name, None);
                        fired.push(Fired {
                            said: format!("{}: power {got}%", rule.name),
                            stop: false,
                        });
                    }
                    Err(why) => {
                        // Not worth keeping the station off the air.
                        state.problem(&rule.name, Some(format!("the power is not set: {why}")));
                        state.power = None;
                        state.again = Some(Instant::now() + AGAIN);
                    }
                }
            }
        }
        if state.stopped != mark(&stop) {
            state.stopped = mark(&stop);
            if let Some(rule) = &stop {
                fired.push(Fired {
                    said: format!("{}: transmitting is stopped", rule.name),
                    stop: true,
                });
            }
        }
        state.unseen = false;
        self.seen.notify_all();
        fired
    }

    /// The meters that a rule has an eye on.
    pub(crate) fn watches(&self) -> Vec<Meter> {
        let state = self.lock();
        let watched = |meter: &Meter| {
            let on =
                |r: &Rule| r.on && matches!(r.when, When::Meter { meter: m, .. } if m == *meter);
            state.rules.iter().any(on)
        };
        Meter::ALL.into_iter().filter(watched).collect()
    }

    /// Hold the limits against what was read just now. `has` says whether the
    /// radio has a meter at all.
    pub(crate) fn judge(
        &self,
        asked: &[Meter],
        read: &RadioMeters,
        has: impl Fn(Meter) -> bool,
    ) -> Vec<Fired> {
        let mut state = self.lock();
        let mut fired = Vec::new();
        for rule in state.rules.clone() {
            let When::Meter {
                meter,
                above,
                limit,
            } = rule.when
            else {
                continue;
            };
            if !rule.on || !asked.contains(&meter) {
                continue;
            }
            let missing = !has(meter);
            state.problem(
                &rule.name,
                missing.then(|| "the radio does not tell this. Nothing is watched".into()),
            );
            let value = meter.of(read);
            let past = value.is_some_and(|v| if above { v > limit } else { v < limit });
            let old = state.past.iter().position(|(name, _)| *name == rule.name);
            let before = old.map_or(0, |at| state.past.swap_remove(at).1);
            if !past {
                continue;
            }
            state
                .past
                .push((rule.name.clone(), before.saturating_add(1)));
            if let (Some(value), true) = (value, before + 1 == READINGS) {
                fired.push(Fired {
                    said: format!("{}: {}", rule.name, meter.say(value)),
                    stop: rule.then.stop,
                });
            }
        }
        fired
    }

    /// A key looks at the rules first.
    pub(crate) fn guard(self: &Arc<Self>, ptt: Box<dyn Ptt>) -> Box<dyn Ptt> {
        Box::new(Ruled {
            ptt,
            rules: Arc::clone(self),
        })
    }
}

fn shown(state: &State) -> Vec<Shown> {
    let problem = |rule: &Rule| {
        let found = state.problems.iter().find(|(name, _)| *name == rule.name);
        found.map(|(_, text)| text.clone()).unwrap_or_default()
    };
    let show = |rule: &Rule| Shown {
        rule: rule.clone(),
        problem: problem(rule),
    };
    state.rules.iter().map(show).collect()
}

struct Ruled {
    ptt: Box<dyn Ptt>,
    rules: Arc<Rules>,
}

impl Ptt for Ruled {
    fn set(&mut self, on: bool) -> io::Result<()> {
        if !on {
            // The radio first: nothing here may delay it.
            self.ptt.set(false)?;
            self.rules.lock().keyed = false;
            return Ok(());
        }
        let refuse = |why: String| Err(io::Error::new(ErrorKind::ResourceBusy, why));
        let until = Instant::now() + PATIENCE;
        let mut state = self.rules.lock();
        loop {
            let unseen = state.unseen && self.rules.by_dial(&state);
            let behind = || self.rules.amplifier.as_ref().and_then(|a| a.behind());
            let why = if unseen {
                "the rules have not looked at the new dial yet".into()
            } else if let Some(why) = behind() {
                why
            } else {
                break;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return refuse(why);
            }
            // The amplifier wakes nobody.
            let left = left.min(Duration::from_millis(50));
            let waited = self.rules.seen.wait_timeout(state, left);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        if let Some(why) = &state.blocked {
            return refuse(why.clone());
        }
        // From here no antenna is switched. The lock is not kept while the
        // radio is asked: the thread that switches takes the two in turn.
        state.keyed = true;
        drop(state);
        // When this fails the radio may be keyed all the same. The unkey that
        // follows a refused key says that it is not.
        self.ptt.set(true)
    }

    fn describe(&self) -> String {
        self.ptt.describe()
    }

    fn still_keyed(&mut self) -> bool {
        self.ptt.still_keyed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dial(name: &str, bands: &[&str], modes: &[Kind], then: Then) -> Rule {
        Rule {
            name: name.into(),
            on: true,
            when: When::Dial {
                bands: bands.iter().map(ToString::to_string).collect(),
                modes: modes.to_vec(),
            },
            then,
        }
    }

    fn limit(name: &str, meter: Meter, above: bool, limit: f64) -> Rule {
        Rule {
            name: name.into(),
            on: true,
            when: When::Meter {
                meter,
                above,
                limit,
            },
            then: Then {
                stop: true,
                ..Then::default()
            },
        }
    }

    fn beam() -> Then {
        Then {
            antenna: Some("Beam".into()),
            ..Then::default()
        }
    }

    #[test]
    fn a_rule_fits_its_bands_and_modes() {
        let rule = dial("a", &["20 m", "15 m"], &[Kind::Cw, Kind::Data], beam());
        assert!(rule.fits(Some("20 m"), Kind::of("CWR")));
        assert!(rule.fits(Some("15 m"), Kind::of("PKTUSB")));
        assert!(!rule.fits(Some("20 m"), Kind::of("USB")));
        assert!(!rule.fits(Some("40 m"), Kind::of("CW")));
        assert!(!rule.fits(None, Kind::of("CW")));
        assert!(dial("b", &[], &[], beam()).fits(None, None));
        for (mode, kind) in [
            ("USB-D", Kind::Data),
            ("LSB", Kind::Ssb),
            ("WFM", Kind::Fm),
            ("AM", Kind::Am),
        ] {
            assert_eq!(Kind::of(mode), Some(kind), "{mode}");
        }
    }

    #[test]
    fn slips_are_refused() {
        assert!(dial("a", &["20 m"], &[], beam()).check().is_ok());
        assert!(dial("a", &["21 m"], &[], beam()).check().is_err());
        assert!(dial(" ", &[], &[], beam()).check().is_err());
        assert!(dial("a", &[], &[], Then::default()).check().is_err());
        assert!(limit("a", Meter::Swr, true, 3.0).check().is_ok());
        assert!(limit("a", Meter::Swr, true, 0.0).check().is_err());
        let mut odd = limit("a", Meter::Swr, true, 3.0);
        odd.then = beam();
        assert!(odd.check().is_err());
        // Nothing that transmits can be written.
        let text = r#"{"name":"a","on":true,"when":{"is":"dial"},"then":{"transmit":true}}"#;
        assert!(serde_json::from_str::<Rule>(text).is_err());
    }

    #[test]
    fn a_limit_is_passed_twice_before_it_counts_and_then_once() {
        let rules = Rules::open(None, None).unwrap();
        rules.lock().rules = vec![
            limit("High SWR", Meter::Swr, true, 3.0),
            limit("Low battery", Meter::Volts, false, 11.5),
        ];
        assert_eq!(rules.watches(), [Meter::Swr, Meter::Volts]);
        let read = |swr: u32| RadioMeters {
            swr_hundredths: Some(swr),
            supply_mv: Some(12_800),
            ..RadioMeters::default()
        };
        let judge = |swr| rules.judge(&Meter::ALL, &read(swr), |_| true);
        assert!(judge(120).is_empty());
        assert!(judge(500).is_empty());
        assert!(judge(120).is_empty(), "it was a slip");
        assert!(judge(500).is_empty());
        let fired = judge(520);
        assert_eq!(fired[0].said, "High SWR: the SWR was 5.2");
        assert!(fired[0].stop && fired.len() == 1);
        assert!(judge(530).is_empty(), "it was said");
        // A meter that was not asked for says nothing.
        assert!(rules
            .judge(&[Meter::Volts], &read(120), |_| true)
            .is_empty());
        assert!(judge(540).is_empty());
        rules.judge(&[Meter::Swr], &RadioMeters::default(), |_| false);
        assert!(rules.shown()[0].problem.contains("does not tell"));
    }

    #[test]
    fn they_are_kept_in_order_and_a_broken_file_is_not_ignored() {
        let dir = std::env::temp_dir().join(format!("fathom-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("rules.json");
        let rules = Rules::open(Some(file.clone()), None).unwrap();
        let keep = |rule: Rule, was: Option<&str>| {
            let was = was.map(String::from);
            rules.change(Change::Keep { rule, was }).map(|l| l.len())
        };
        assert_eq!(keep(dial("a", &[], &[], beam()), None), Ok(1));
        assert_eq!(keep(limit("b", Meter::Swr, true, 3.0), None), Ok(2));
        assert!(keep(dial("a", &[], &[], beam()), None).is_err());
        assert!(keep(dial("b", &[], &[], beam()), Some("a")).is_err());
        assert_eq!(keep(dial("c", &[], &[], beam()), Some("a")), Ok(2));
        rules.change(Change::Up { name: "b".into() }).unwrap();
        let off = Change::Switch {
            name: "b".into(),
            on: false,
        };
        rules.change(off).unwrap();
        let again = Rules::open(Some(file.clone()), None).unwrap();
        let names: Vec<_> = again
            .shown()
            .iter()
            .map(|s| (s.rule.name.clone(), s.rule.on))
            .collect();
        assert_eq!(names, [("b".into(), false), ("c".into(), true)]);
        assert!(rules.change(Change::Remove { name: "a".into() }).is_err());
        std::fs::write(&file, "[{}]").unwrap();
        assert!(Rules::open(Some(file), None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
