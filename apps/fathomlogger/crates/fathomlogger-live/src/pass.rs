//! A spot that one operator hands to another, so the station that can work it
//! gets it. It is shown there. Nothing is tuned, drafted or logged by it, and
//! it is kept in memory only.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use fathom_pairing::secret;
use fathomlogger_core::Callsign;
use serde::{Deserialize, Serialize};

/// A spot is of no more use after this.
const GOOD_FOR: Duration = Duration::from_secs(600);
/// Spots kept for one computer. The oldest go first.
const MOST: usize = 20;
const TEXT: usize = 80;

/// A park, a summit or another place that counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub program: String,
    pub reference: String,
}

/// Whom to work, and where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spot {
    pub call: String,
    pub freq_hz: u64,
    pub mode: String,
    #[serde(default)]
    pub grid: Option<String>,
    #[serde(default)]
    pub places: Vec<Place>,
    #[serde(default)]
    pub comment: String,
}

impl Spot {
    /// It names a station and a frequency, in words that fit on a line.
    fn sound(&self) -> bool {
        let line = |text: &str| text.chars().count() <= TEXT && !text.chars().any(char::is_control);
        let place = |p: &Place| {
            !p.reference.is_empty()
                && p.program.len() <= 10
                && line(&p.program)
                && line(&p.reference)
        };
        Callsign::parse(&self.call).is_ok()
            && (100_000..=300_000_000_000).contains(&self.freq_hz)
            && self.mode.len() <= 16
            && line(&self.mode)
            && line(self.grid.as_deref().unwrap_or_default())
            && line(&self.comment)
            && self.places.len() <= 5
            && self.places.iter().all(place)
    }
}

/// A spot on its way, or here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passed {
    pub id: String,
    /// The computer that passed it.
    pub from: String,
    pub spot: Spot,
}

impl Passed {
    pub(crate) fn new(from: &str, spot: Spot) -> Result<Self, String> {
        let id = secret::id()?;
        let from = from.into();
        let passed = Self { id, from, spot };
        if passed.sound() {
            return Ok(passed);
        }
        Err("this spot has no call, or no frequency, that can be passed".into())
    }

    fn sound(&self) -> bool {
        let short = |text: &str| text.len() <= TEXT && !text.chars().any(char::is_control);
        !self.id.is_empty() && short(&self.id) && short(&self.from) && self.spot.sound()
    }
}

struct Kept {
    since: Instant,
    passed: Passed,
    /// The operator put it away. Its id is kept, as it may arrive again.
    away: bool,
}

#[derive(Default)]
struct Pile(Vec<Kept>);

impl Pile {
    fn add(&mut self, passed: Passed, now: Instant) {
        self.0
            .retain(|kept| now.saturating_duration_since(kept.since) < GOOD_FOR);
        if self.0.iter().any(|kept| kept.passed.id == passed.id) {
            return;
        }
        if self.0.len() >= MOST {
            self.0.remove(0);
        }
        self.0.push(Kept {
            since: now,
            passed,
            away: false,
        });
    }

    fn list(&self, now: Instant) -> Vec<Passed> {
        let good =
            |kept: &&Kept| !kept.away && now.saturating_duration_since(kept.since) < GOOD_FOR;
        let good = self.0.iter().filter(good);
        good.map(|kept| kept.passed.clone()).collect()
    }
}

/// The spots at one computer: those for its operator, and those that others
/// have yet to fetch.
#[derive(Default)]
pub(crate) struct Mail {
    here: Pile,
    there: HashMap<String, Pile>,
}

impl Mail {
    /// Something arrived for this operator. A repeat changes nothing.
    pub(crate) fn receive(&mut self, passed: Passed) {
        if passed.sound() {
            self.here.add(passed, Instant::now());
        }
    }

    /// Keep it until the computer `to` says that it has it.
    pub(crate) fn hold(&mut self, to: &str, passed: Passed) {
        self.there
            .entry(to.into())
            .or_default()
            .add(passed, Instant::now());
    }

    /// The computer `to` has all of `got`. What else is there for it?
    pub(crate) fn fetch(&mut self, to: &str, got: &[String]) -> Vec<Passed> {
        let Some(pile) = self.there.get_mut(to) else {
            return Vec::new();
        };
        pile.0.retain(|kept| !got.contains(&kept.passed.id));
        pile.list(Instant::now())
    }

    pub(crate) fn here(&self) -> Vec<Passed> {
        self.here.list(Instant::now())
    }

    /// Everything that arrived, also what the operator put away.
    pub(crate) fn got(&self) -> Vec<String> {
        let kept = self.here.0.iter();
        kept.map(|kept| kept.passed.id.clone()).collect()
    }

    pub(crate) fn put_away(&mut self, id: &str) {
        for kept in &mut self.here.0 {
            kept.away |= kept.passed.id == id;
        }
    }

    /// The computer `to` is out of the log.
    pub(crate) fn forget(&mut self, to: &str) {
        self.there.remove(to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot() -> Spot {
        Spot {
            call: "K1ABC/P".into(),
            freq_hz: 14_062_000,
            mode: "CW".into(),
            grid: Some("FN31".into()),
            places: vec![Place {
                program: "SOTA".into(),
                reference: "W1/XX-001".into(),
            }],
            comment: "weak".into(),
        }
    }

    #[test]
    fn only_a_spot_that_fits_is_passed() {
        assert!(Passed::new("Tent 2", spot()).is_ok());
        let changes: [fn(&mut Spot); 6] = [
            |s| s.call = "nobody".into(),
            |s| s.freq_hz = 0,
            |s| s.mode = "a\nb".into(),
            |s| s.comment = "x".repeat(TEXT + 1),
            |s| s.places[0].reference.clear(),
            |s| s.places = vec![s.places[0].clone(); 6],
        ];
        for (n, change) in changes.iter().enumerate() {
            let mut bad = spot();
            change(&mut bad);
            assert!(Passed::new("Tent 2", bad).is_err(), "{n}");
        }
    }

    #[test]
    fn a_spot_is_shown_once_and_goes_when_it_is_old_or_too_many_came() {
        let mut mail = Mail::default();
        let first = Passed::new("Tent 2", spot()).unwrap();
        let (one, id) = (vec![first.clone()], vec![first.id.clone()]);
        mail.receive(first.clone());
        mail.receive(first.clone());
        assert_eq!(mail.here(), one);
        mail.put_away(&first.id);
        mail.receive(first.clone());
        assert!(mail.here().is_empty());
        assert_eq!(mail.got(), id);

        mail.hold("b", first.clone());
        assert_eq!(mail.fetch("b", &[]), one);
        // The answer may have been lost, so it is told again until confirmed.
        assert_eq!(mail.fetch("b", &[]), one);
        assert!(mail.fetch("a", &[]).is_empty());
        assert!(mail.fetch("b", &id).is_empty());

        let mut pile = Pile::default();
        let now = Instant::now();
        for _ in 0..MOST + 3 {
            pile.add(Passed::new("Tent 2", spot()).unwrap(), now);
        }
        assert_eq!(pile.list(now).len(), MOST);
        assert!(pile.list(now + GOOD_FOR).is_empty());
        pile.add(first, now + GOOD_FOR);
        assert_eq!(pile.0.len(), 1);
    }
}
