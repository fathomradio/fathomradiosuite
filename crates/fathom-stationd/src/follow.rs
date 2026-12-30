// SPDX-License-Identifier: GPL-2.0-or-later

//! A radio whose dial follows that of another radio on this computer.
//!
//! The operator asks for it when the station starts. It only ever sets the
//! dial and the mode. It waits while this radio transmits, an app holds the
//! transmitter or follows a satellite, or the other radio does not answer. As
//! soon as anybody tunes this radio itself it stops until the operator says
//! go.

use fathom_ipc::{RadioReport, RadioState};

/// A radio may round the dial. More than this is somebody at the knob.
const ROUNDED_HZ: u64 = 100;

pub(crate) struct Follow {
    name: String,
    /// The other radio's dial and mode that were last acted on.
    seen: Option<(u64, String)>,
    /// Where this radio was put.
    placed: Option<u64>,
    /// The radio has not said yet that it is there.
    moving: bool,
    paused: Option<String>,
}

impl Follow {
    pub(crate) fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            seen: None,
            placed: None,
            moving: false,
            paused: None,
        }
    }

    /// Why it waits for the operator.
    pub(crate) fn paused(&self) -> Option<String> {
        self.paused.clone()
    }

    pub(crate) fn pause(&mut self, why: &str) {
        self.paused = Some(why.into());
        self.moving = false;
    }

    /// The operator says go.
    pub(crate) fn resume(&mut self) {
        *self = Self::new(&self.name);
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.moving
    }

    /// The radio did what [`Follow::next`] wanted, or not.
    pub(crate) fn arrived(&mut self, outcome: Result<(), &str>) {
        self.moving = false;
        if let Err(why) = outcome {
            self.pause(&format!("the radio did not take it: {why}"));
        }
    }

    /// Where this radio has to go now. `at` is its own dial and mode, and
    /// `free` whether it may be tuned.
    pub(crate) fn next(
        &mut self,
        radios: &[RadioReport],
        at: (u64, &str),
        free: bool,
    ) -> Option<(u64, Option<String>)> {
        if self.paused.is_some() || self.moving {
            return None;
        }
        if self.placed.is_some_and(|hz| hz.abs_diff(at.0) > ROUNDED_HZ) {
            self.pause("this radio was tuned by itself");
            return None;
        }
        let other = radios
            .iter()
            .find(|r| r.name.to_lowercase() == self.name.trim().to_lowercase())?;
        if other.follows.is_some() {
            self.pause("the other radio follows one itself");
            return None;
        }
        let answers = matches!(other.state, RadioState::Receives | RadioState::Transmits);
        if !free || !answers || other.freq_hz == 0 {
            return None;
        }
        let now = (other.freq_hz, other.mode.clone());
        if self.seen.as_ref() == Some(&now) {
            return None;
        }
        self.seen = Some(now);
        self.placed = Some(other.freq_hz);
        self.moving = true;
        let mode = (!other.mode.is_empty() && other.mode != at.1).then(|| other.mode.clone());
        Some((other.freq_hz, mode))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lead(freq_hz: u64, state: RadioState) -> Vec<RadioReport> {
        vec![RadioReport {
            name: "Main".into(),
            state,
            freq_hz,
            mode: "CW".into(),
            ..RadioReport::default()
        }]
    }

    #[test]
    fn it_goes_where_the_other_goes_until_somebody_tunes_it() {
        let mut follow = Follow::new("main");
        let on = lead(14_025_000, RadioState::Receives);
        assert_eq!(follow.next(&on, (7_000_000, "USB"), false), None);
        assert_eq!(
            follow.next(&on, (7_000_000, "USB"), true),
            Some((14_025_000, Some("CW".into())))
        );
        // Once, and not again before the radio is there.
        let further = lead(14_030_000, RadioState::Transmits);
        assert_eq!(follow.next(&further, (7_000_000, "USB"), true), None);
        follow.arrived(Ok(()));
        // The radio rounds. That is not the operator.
        assert_eq!(
            follow.next(&further, (14_025_010, "CW"), true),
            Some((14_030_000, None))
        );
        follow.arrived(Ok(()));
        for gone in [RadioState::Off, RadioState::Quiet, RadioState::Unsure] {
            let gone = lead(7_010_000, gone);
            assert_eq!(follow.next(&gone, (14_030_000, "CW"), true), None);
        }
        assert_eq!(follow.next(&[], (14_030_000, "CW"), true), None);
        assert_eq!(follow.next(&further, (14_040_000, "CW"), true), None);
        assert!(follow.paused().unwrap().contains("by itself"));
        let moved = lead(14_050_000, RadioState::Receives);
        assert_eq!(follow.next(&moved, (14_040_000, "CW"), true), None);
        follow.resume();
        assert!(follow.next(&moved, (14_040_000, "CW"), true).is_some());
        follow.arrived(Err("no"));
        assert!(follow.paused().unwrap().contains("no"));
    }

    #[test]
    fn radios_do_not_follow_in_a_circle() {
        let mut on = lead(14_025_000, RadioState::Receives);
        on[0].follows = Some("Second".into());
        let mut follow = Follow::new("Main");
        assert_eq!(follow.next(&on, (7_000_000, "CW"), true), None);
        assert!(follow.paused().unwrap().contains("follows one itself"));
    }
}
