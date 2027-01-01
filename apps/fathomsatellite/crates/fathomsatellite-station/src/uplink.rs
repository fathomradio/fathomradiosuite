//! What the radio is to transmit on while a pass is followed.
//!
//! It is worked out from the uplink that is published for the satellite and
//! the place in its passband that the operator listens to. A predicted
//! downlink is never sent back up. Only the station sets it, and only the
//! operator keys.

use std::time::Instant;

use fathom_ipc::UplinkStep;
use fathomsatellite_core::{Transponder, TuningError};

use crate::dial::Dial;

/// The transmit side of a pass, as the operator chose it.
#[derive(Debug, Clone, PartialEq)]
pub struct Uplink {
    /// What the satellite hears, low end first, Hz. Both are equal for one
    /// frequency.
    pub band: (f64, f64),
    /// The high end comes down at the low end.
    pub inverting: bool,
    /// Mode to transmit in. None leaves the radio's.
    pub mode: Option<String>,
    /// CTCSS tone, Hz.
    pub tone_hz: Option<f64>,
    /// Set it when the operator asks, and not again by itself, for a radio
    /// that has to change its VFO to be set.
    pub once: bool,
}

impl Uplink {
    /// Why it cannot be used with this downlink, if it cannot.
    pub(crate) fn problem(&self, passband: Option<(f64, f64)>) -> Option<String> {
        let (low, high) = self.band;
        if !(low >= 1e6 && high <= 100e9 && low <= high) {
            return Some("This uplink is not a frequency a radio can be set to.".into());
        }
        if self.tone_hz.is_some_and(|t| !(67.0..=254.1).contains(&t)) {
            return Some("A CTCSS tone is between 67.0 and 254.1 Hz.".into());
        }
        (low < high && self.transponder(passband).is_none()).then(|| {
            "The uplink and the downlink of this transponder are not published as equally wide, so the one cannot be worked out from the other.".into()
        })
    }

    fn transponder(&self, passband: Option<(f64, f64)>) -> Option<Transponder> {
        let hz = |(a, b): (f64, f64)| (a.round() as u64, b.round() as u64);
        let (low, high) = hz(passband?);
        let down = if self.inverting {
            (high, low)
        } else {
            (low, high)
        };
        Transponder::new(hz(self.band), down).ok()
    }

    /// What the satellite has to hear to come down at `downlink_hz`, both at
    /// the satellite. None outside its passband.
    fn at(&self, passband: Option<(f64, f64)>, downlink_hz: f64) -> Option<f64> {
        if self.band.0 == self.band.1 {
            return Some(self.band.0);
        }
        self.transponder(passband)?.uplink_for(downlink_hz)
    }
}

/// The radio's transmit dial over one pass.
#[derive(Debug)]
pub(crate) struct Sender {
    uplink: Uplink,
    passband: Option<(f64, f64)>,
    /// How much lower the dial is than what leaves the antenna, Hz.
    shift_hz: f64,
    dial: Dial,
    /// Set to whole steps of this, Hz.
    grid_hz: f64,
    /// How far the operator has turned it from where it would be, Hz.
    offset_hz: f64,
    /// What was last asked for.
    asked: Option<u64>,
    /// The operator wants it set now.
    due: bool,
}

impl Sender {
    pub(crate) fn new(
        uplink: Uplink,
        passband: Option<(f64, f64)>,
        shift_hz: f64,
        grid_hz: f64,
    ) -> Self {
        let rounds = if grid_hz > 0.0 { 5_000 } else { 0 };
        Self {
            uplink,
            passband,
            shift_hz,
            dial: Dial::unknown(rounds),
            grid_hz,
            offset_hz: 0.0,
            asked: None,
            due: true,
        }
    }

    pub(crate) fn offset_hz(&self) -> f64 {
        self.offset_hz
    }

    /// The transmit dial, once the station has set it.
    pub(crate) fn read(&self) -> Option<u64> {
        self.dial.read().filter(|hz| *hz > 0)
    }

    /// Set it now, without what the operator has turned it by.
    pub(crate) fn recenter(&mut self) {
        self.offset_hz = 0.0;
        self.asked = None;
        self.due = true;
    }

    /// Where the transmit dial belongs now, before the operator's own offset.
    fn ground(
        &self,
        downlink_hz: f64,
        sent: impl Fn(f64) -> Result<f64, TuningError>,
    ) -> Option<f64> {
        let air = sent(self.uplink.at(self.passband, downlink_hz)?).ok()?;
        Some(air - self.shift_hz)
    }

    /// The station has read the transmit dial. `sent` turns a frequency at
    /// the satellite into the one on the ground now.
    pub(crate) fn seen(
        &mut self,
        hz: u64,
        downlink_hz: f64,
        sent: impl Fn(f64) -> Result<f64, TuningError>,
    ) {
        if self.dial.seen(hz) {
            if let Some(ground) = self.ground(downlink_hz, sent) {
                self.offset_hz = hz as f64 - ground;
            }
            self.asked = None;
            self.due = false;
        }
    }

    /// Look at the orbit again. False when the spot the operator listens to
    /// has no uplink, and the transmit dial is left as it is.
    pub(crate) fn look(
        &mut self,
        downlink_hz: f64,
        sent: impl Fn(f64) -> Result<f64, TuningError>,
    ) -> bool {
        let Some(ground) = self.ground(downlink_hz, sent) else {
            return false;
        };
        if self.uplink.once && !self.due {
            return true;
        }
        let want = on_grid(ground + self.offset_hz, self.grid_hz);
        let moved = self
            .asked
            .is_none_or(|last| last.abs_diff(want) >= if self.grid_hz > 0.0 { 1 } else { 20 });
        if moved {
            self.asked = Some(want);
            self.dial.want(want);
        }
        self.due = false;
        true
    }

    /// The step to send now.
    pub(crate) fn next(&mut self, now: Instant) -> Option<UplinkStep> {
        let (from, to_hz) = self.dial.next(now)?;
        Some(UplinkStep {
            from_hz: Some(from).filter(|hz| *hz > 0),
            to_hz,
            mode: self.uplink.mode.clone(),
            tone_dhz: self.uplink.tone_hz.map(|t| (t * 10.0).round() as u32),
        })
    }
}

/// The nearest whole step, or the nearest hertz without one.
pub(crate) fn on_grid(hz: f64, grid_hz: f64) -> u64 {
    if grid_hz > 0.0 {
        ((hz / grid_hz).round() * grid_hz) as u64
    } else {
        hz.round() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: (f64, f64) = (435_800_000.0, 435_900_000.0);

    fn linear() -> Uplink {
        Uplink {
            band: (145_900_000.0, 146_000_000.0),
            inverting: true,
            mode: Some("LSB".into()),
            tone_hz: None,
            once: false,
        }
    }

    fn still(hz: f64) -> Result<f64, TuningError> {
        Ok(hz)
    }

    #[test]
    fn the_place_in_the_passband_decides_the_uplink() {
        assert_eq!(linear().at(Some(DOWN), 435_810_000.0), Some(145_990_000.0));
        let straight = Uplink {
            inverting: false,
            ..linear()
        };
        assert_eq!(straight.at(Some(DOWN), 435_810_000.0), Some(145_910_000.0));
        assert_eq!(linear().at(Some(DOWN), 435_950_000.0), None);
        assert!(linear().problem(Some(DOWN)).is_none());
        assert!(linear()
            .problem(Some((DOWN.0, DOWN.1 + 5_000.0)))
            .unwrap()
            .contains("equally wide"));
        assert!(linear().problem(None).is_some());
        let fm = Uplink {
            band: (145_900_000.0, 145_900_000.0),
            tone_hz: Some(67.0),
            ..linear()
        };
        assert!(fm.problem(None).is_none());
        assert_eq!(fm.at(None, 1.0), Some(145_900_000.0));
        let odd = Uplink {
            tone_hz: Some(1750.0),
            ..fm
        };
        assert!(odd.problem(None).unwrap().contains("CTCSS"));
    }

    #[test]
    fn it_follows_the_receiver_and_keeps_the_operators_offset() {
        let t = Instant::now();
        let mut send = Sender::new(linear(), Some(DOWN), 0.0, 0.0);
        assert!(send.look(435_850_000.0, still));
        let first = send.next(t).unwrap();
        assert_eq!((first.from_hz, first.to_hz), (None, 145_950_000));
        send.seen(145_950_000, 435_850_000.0, still);
        // Nothing moved, so nothing is sent.
        assert!(send.look(435_850_000.0, still));
        assert_eq!(send.next(t), None);
        // The receiver goes up, so an inverting uplink goes down.
        assert!(send.look(435_860_000.0, still));
        assert_eq!(send.next(t).unwrap().to_hz, 145_940_000);
        send.seen(145_940_000, 435_860_000.0, still);
        // The operator nets their own signal by ear.
        send.seen(145_940_300, 435_860_000.0, still);
        assert!((send.offset_hz() - 300.0).abs() < 1.0);
        assert!(send.look(435_850_000.0, still));
        let step = send.next(t).unwrap();
        assert_eq!((step.from_hz, step.to_hz), (Some(145_940_300), 145_950_300));
        send.seen(145_950_300, 435_850_000.0, still);
        send.recenter();
        assert!(send.look(435_850_000.0, still));
        assert_eq!(send.next(t).unwrap().to_hz, 145_950_000);
        // A spot beside the transponder has no uplink.
        assert!(!send.look(435_950_000.0, still));
    }

    #[test]
    fn once_is_once_until_it_is_asked_for_again() {
        let t = Instant::now();
        let once = Uplink {
            once: true,
            ..linear()
        };
        let mut send = Sender::new(once, Some(DOWN), 0.0, 0.0);
        assert!(send.look(435_850_000.0, still));
        assert!(send.next(t).is_some());
        send.seen(145_950_000, 435_850_000.0, still);
        assert!(send.look(435_860_000.0, still));
        assert_eq!(send.next(t), None);
        send.recenter();
        assert!(send.look(435_860_000.0, still));
        assert_eq!(send.next(t).unwrap().to_hz, 145_940_000);
    }

    #[test]
    fn fm_goes_in_whole_kilohertz() {
        assert_eq!(on_grid(145_803_499.0, 1_000.0), 145_803_000);
        assert_eq!(on_grid(145_803_500.4, 1_000.0), 145_804_000);
        assert_eq!(on_grid(145_803_499.6, 0.0), 145_803_500);
    }
    #[test]
    fn a_transverter_moves_the_dial_and_keeps_the_steps_whole() {
        let fm = Uplink {
            band: (1_267_350_000.0, 1_267_350_000.0),
            ..linear()
        };
        // Its own frequency is not a whole kilohertz.
        let mut send = Sender::new(fm, None, 1_239_000_300.0, 1_000.0);
        let t = Instant::now();
        assert!(send.look(1.0, still));
        assert_eq!(send.next(t).unwrap().to_hz, 28_350_000);
        send.seen(28_350_000, 1.0, still);
        // The operator turns it, and it is kept as an offset.
        send.seen(28_360_000, 1.0, still);
        assert!((send.offset_hz() - 10_300.0).abs() < 1.0);
    }
}
