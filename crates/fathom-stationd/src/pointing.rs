// SPDX-License-Identifier: GPL-2.0-or-later

//! A pointing request that waits for the operator, and the one turn it
//! allows.
//!
//! An app asks to point the antenna somewhere. The panel shows from where to
//! where it would turn. The rotator moves only after the operator presses
//! **Turn** there, once, and stops for good on a second press, on anything
//! that goes wrong, and when it takes too long.

use std::time::{Duration, Instant};

use fathom_ipc::{PointRequest, PointStep, PointingReport, RotatorLimits, RotatorState};

/// How long a request waits for the operator.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);
/// A turn that takes longer than this is stopped.
const TURN_WITHIN: Duration = Duration::from_secs(180);
/// Close enough to have arrived, in degrees, once it stands still.
const THERE_DEG: f64 = 3.0;
/// Standing still is no change for this long.
const STILL_FOR: Duration = Duration::from_secs(3);
/// The outcome stays on the panel this long.
const SHOWN_FOR: Duration = Duration::from_secs(15);

/// A click on the panel about the request it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Wish {
    Turn,
    Ignore,
    Stop,
}

enum State {
    Waiting,
    Turning(PointStep),
    /// How it ended.
    Over(String),
}

struct Pending {
    id: u64,
    request: PointRequest,
    state: State,
    until: Instant,
    /// Where it was last seen to move to, and when.
    moved: Option<(RotatorState, Instant)>,
}

/// The one request, if there is one.
#[derive(Default)]
pub(crate) struct Pointing {
    now: Option<Pending>,
}

impl Pointing {
    /// Put a request before the operator, under a number no other has. A
    /// newer one takes the place of one that waits, and never of a turn.
    pub(crate) fn ask(&mut self, id: u64, request: PointRequest, now: Instant) {
        if self.is_turning() {
            return;
        }
        self.now = Some(Pending {
            id,
            request,
            state: State::Waiting,
            until: now + ANSWER_WITHIN,
            moved: None,
        });
    }

    pub(crate) fn is_turning(&self) -> bool {
        matches!(
            self.now,
            Some(Pending {
                state: State::Turning(_),
                ..
            })
        )
    }

    /// The operator pressed **Turn** for request `id`. Returns where to.
    pub(crate) fn turn(
        &mut self,
        id: u64,
        limits: RotatorLimits,
        rotator: Option<RotatorState>,
        now: Instant,
    ) -> Option<PointStep> {
        let pending = self
            .now
            .as_mut()
            .filter(|p| p.id == id && matches!(p.state, State::Waiting))?;
        match plan(&pending.request, limits, rotator) {
            Ok(to) => {
                pending.state = State::Turning(to);
                pending.until = now + TURN_WITHIN;
                Some(to)
            }
            Err(why) => {
                pending.state = State::Over(why.into());
                pending.until = now + SHOWN_FOR;
                None
            }
        }
    }

    /// Drop request `id` when it still waits.
    pub(crate) fn ignore(&mut self, id: u64) {
        if matches!(&self.now, Some(p) if p.id == id && matches!(p.state, State::Waiting)) {
            self.now = None;
        }
    }

    /// End a turn. Returns whether there was one.
    pub(crate) fn end(&mut self, why: &str, now: Instant) -> bool {
        let turning = self.is_turning();
        if let Some(pending) = self.now.as_mut().filter(|_| turning) {
            pending.state = State::Over(why.into());
            pending.until = now + SHOWN_FOR;
        }
        turning
    }

    /// Whether request `id` is the one that turns.
    pub(crate) fn turns(&self, id: u64) -> bool {
        self.is_turning() && self.now.as_ref().is_some_and(|p| p.id == id)
    }

    /// Follow the clock and the rotator. Returns why a turn has to end now.
    pub(crate) fn watch(
        &mut self,
        rotator: Option<RotatorState>,
        now: Instant,
    ) -> Option<&'static str> {
        let pending = self.now.as_mut()?;
        let late = now >= pending.until;
        match &pending.state {
            State::Turning(to) => match rotator.filter(|r| !r.stale) {
                None => Some("The rotator stopped answering"),
                Some(at) if near(at, *to) && still(&mut pending.moved, at, now) => {
                    Some("The antenna is there")
                }
                Some(_) if late => Some("The antenna did not get there in 3 minutes"),
                Some(_) => None,
            },
            _ => {
                if late {
                    self.now = None;
                }
                None
            }
        }
    }

    pub(crate) fn report(
        &self,
        limits: Option<RotatorLimits>,
        rotator: Option<RotatorState>,
        now: Instant,
    ) -> Option<PointingReport> {
        let pending = self.now.as_ref()?;
        let (turning, to, note) = match &pending.state {
            State::Turning(to) => (true, Some(*to), None),
            State::Over(why) => (false, None, Some(why.clone())),
            State::Waiting => match plan(&pending.request, limits?, rotator) {
                Ok(to) => (false, Some(to), None),
                Err(why) => (false, None, Some(why.to_string())),
            },
        };
        let left = pending.until.saturating_duration_since(now).as_millis();
        Some(PointingReport {
            id: pending.id,
            client: pending.request.client.clone(),
            target: pending.request.target.clone(),
            azimuth_deg: pending.request.azimuth_deg,
            long_path: pending.request.long_path,
            to,
            turning,
            over: matches!(pending.state, State::Over(_)),
            note,
            left_ms: u64::try_from(left).unwrap_or(u64::MAX),
        })
    }
}

fn plan(
    request: &PointRequest,
    limits: RotatorLimits,
    rotator: Option<RotatorState>,
) -> Result<PointStep, &'static str> {
    // From an unknown place the shortest way is unknown too, and so is
    // whether it moves at all.
    let from = rotator
        .filter(|r| !r.stale)
        .ok_or("The rotator is not answering")?;
    limits
        .shortest(request.azimuth_deg, request.elevation_deg, &from)
        .ok_or("The rotator cannot turn there within its limits")
}

/// Whether it has stood still for a while. Ending the turn stops the rotator,
/// which must not cut the last degrees short.
fn still(moved: &mut Option<(RotatorState, Instant)>, at: RotatorState, now: Instant) -> bool {
    match moved {
        Some((was, since))
            if (was.azimuth_deg - at.azimuth_deg).abs() < 0.1
                && (was.elevation_deg - at.elevation_deg).abs() < 0.1 =>
        {
            now.saturating_duration_since(*since) >= STILL_FOR
        }
        _ => {
            *moved = Some((at, now));
            false
        }
    }
}

/// Some rotators count on past 360 and some start over, so a full turn is
/// not a difference.
fn near(at: RotatorState, to: PointStep) -> bool {
    let off = (at.azimuth_deg - to.azimuth_deg).rem_euclid(360.0);
    off.min(360.0 - off) <= THERE_DEG && (at.elevation_deg - to.elevation_deg).abs() <= THERE_DEG
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(azimuth_deg: f64) -> Option<RotatorState> {
        Some(RotatorState {
            azimuth_deg,
            elevation_deg: 0.0,
            stale: false,
        })
    }

    fn request(azimuth_deg: f64) -> PointRequest {
        PointRequest {
            request_id: "p".into(),
            target: "K1ABC".into(),
            azimuth_deg,
            ..PointRequest::default()
        }
    }

    #[test]
    fn only_the_operators_press_turns_and_only_once() {
        let (mut p, limits, t) = (
            Pointing::default(),
            RotatorLimits::default(),
            Instant::now(),
        );
        assert!(p.turn(1, limits, at(0.0), t).is_none(), "nothing asked");
        p.ask(1, request(90.0), t);
        let shown = p.report(Some(limits), at(0.0), t).unwrap();
        assert_eq!(shown.to.unwrap().azimuth_deg, 90.0);
        assert!(!shown.turning && !shown.over);
        // A newer request must not be answered by a press on the older one.
        p.ask(2, request(180.0), t);
        assert!(p.turn(1, limits, at(0.0), t).is_none());
        assert_eq!(p.turn(2, limits, at(0.0), t).unwrap().azimuth_deg, 180.0);
        assert!(p.turn(2, limits, at(0.0), t).is_none(), "pressed twice");
        // It gives way to nothing while it turns.
        p.ask(3, request(10.0), t);
        assert!(p.turns(2) && !p.turns(3));
        assert_eq!(p.watch(at(100.0), t), None);
        // Close, and still moving.
        assert_eq!(p.watch(at(178.0), t), None);
        assert_eq!(p.watch(at(180.0), t + STILL_FOR), None);
        let t = t + STILL_FOR * 2;
        assert_eq!(p.watch(at(180.0), t), Some("The antenna is there"));
        assert!(p.end("The antenna is there", t) && !p.end("again", t));
        assert!(p.report(Some(limits), at(178.0), t).unwrap().over);
        p.watch(at(178.0), t + SHOWN_FOR);
        assert!(p.report(Some(limits), at(178.0), t).is_none());
    }

    #[test]
    fn a_turn_ends_with_the_link_and_with_time() {
        let (limits, t) = (RotatorLimits::default(), Instant::now());
        let turning = || {
            let mut p = Pointing::default();
            p.ask(1, request(90.0), t);
            p.turn(1, limits, at(0.0), t).unwrap();
            p
        };
        assert!(turning().watch(None, t).is_some());
        let stale = at(80.0).map(|r| RotatorState { stale: true, ..r });
        assert!(turning().watch(stale, t).is_some());
        assert!(turning().watch(at(40.0), t + TURN_WITHIN).is_some());
        // A request nobody answers goes away and turns nothing.
        let mut p = Pointing::default();
        p.ask(1, request(90.0), t);
        assert!(p.watch(at(0.0), t + ANSWER_WITHIN).is_none());
        assert!(p.turn(1, limits, at(0.0), t).is_none());
        // Neither does one while the rotator is silent.
        p.ask(2, request(90.0), t);
        assert!(p.turn(2, limits, None, t).is_none());
        assert!(p.report(Some(limits), None, t).unwrap().over);
    }
}
