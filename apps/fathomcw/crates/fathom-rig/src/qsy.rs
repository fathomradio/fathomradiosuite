//! Moving a CAT radio so a station lands on the sidetone.
//!
//! A band change can load the radio's band memory (40 m in LSB, say), and
//! some radios move the dial they report when the mode changes (by the CW
//! pitch between SSB and CW). So the mode is read before the move and again
//! after it, and when it changed the dial is checked and set again for the
//! new mode.

use std::time::Duration;

/// How long a radio gets to load its band memory after a band change
/// before its mode is read again.
pub const BAND_MEMORY_SETTLE: Duration = Duration::from_millis(150);

/// A dial this close to the one wanted is on it, in hertz.
const ON_DIAL_HZ: f64 = 0.5;

/// What a CAT radio can do for a QSY.
pub trait QsyRadio {
    /// The mode read now, not at the last poll.
    fn mode_now(&self) -> Option<String>;
    /// The dial read now. `None` when it cannot be read.
    fn dial_now(&self) -> Option<f64> {
        None
    }
    fn set_dial(&self, hz: f64) -> Result<(), String>;
}

/// What a QSY did: the dial set and the radio's mode after it.
#[derive(Clone, Debug, PartialEq)]
pub struct QsyDone {
    pub dial_hz: f64,
    pub mode: Option<String>,
}

impl QsyDone {
    /// The note for the logger's reply, e.g. "radio in LSB".
    #[must_use]
    pub fn note(&self) -> Option<String> {
        self.mode.as_ref().map(|mode| format!("radio in {mode}"))
    }
}

/// Set the dial `dial_for(mode)` returns for the radio's mode.
///
/// After the move the mode is read again. If it changed, the dial for the
/// new mode is set when it differs from the first one, or when the radio
/// reports a dial other than the one wanted.
pub fn qsy_radio(
    radio: &impl QsyRadio,
    dial_for: impl Fn(Option<&str>) -> Result<f64, String>,
    settle: Duration,
) -> Result<QsyDone, String> {
    let before = radio.mode_now();
    let dial = dial_for(before.as_deref())?;
    radio.set_dial(dial)?;
    if !settle.is_zero() {
        std::thread::sleep(settle);
    }
    let after = radio.mode_now();
    if after.is_none() || after == before {
        return Ok(QsyDone {
            dial_hz: dial,
            mode: after.or(before),
        });
    }
    let wanted = dial_for(after.as_deref())?;
    let rule_moved = (wanted - dial).abs() >= ON_DIAL_HZ;
    let radio_moved = radio
        .dial_now()
        .is_some_and(|now| (now - wanted).abs() >= ON_DIAL_HZ);
    if rule_moved || radio_moved {
        radio.set_dial(wanted)?;
        log::info!(
            "QSY: radio changed to {} after the move; dial set again to {wanted:.0} Hz",
            after.as_deref().unwrap_or("?")
        );
    }
    Ok(QsyDone {
        dial_hz: wanted,
        mode: after,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Modes and dials are read in order; each set dial is recorded.
    struct FakeRadio {
        modes: RefCell<Vec<Option<&'static str>>>,
        reads: RefCell<Vec<Option<f64>>>,
        dials: RefCell<Vec<f64>>,
    }

    impl FakeRadio {
        fn new(modes: &[Option<&'static str>], reads: &[Option<f64>]) -> Self {
            Self {
                modes: RefCell::new(modes.iter().rev().copied().collect()),
                reads: RefCell::new(reads.iter().rev().copied().collect()),
                dials: RefCell::new(Vec::new()),
            }
        }
    }

    impl QsyRadio for FakeRadio {
        fn mode_now(&self) -> Option<String> {
            self.modes.borrow_mut().pop().flatten().map(str::to_string)
        }
        fn dial_now(&self) -> Option<f64> {
            self.reads.borrow_mut().pop().flatten()
        }
        fn set_dial(&self, hz: f64) -> Result<(), String> {
            self.dials.borrow_mut().push(hz);
            Ok(())
        }
    }

    /// CW puts the station on the dial; SSB puts it 700 Hz away.
    fn dial_for(station: f64) -> impl Fn(Option<&str>) -> Result<f64, String> {
        move |mode| {
            Ok(match mode {
                Some("LSB") => station + 700.0,
                Some("USB") => station - 700.0,
                _ => station,
            })
        }
    }

    #[test]
    fn the_same_mode_after_the_move_is_one_set() {
        let radio = FakeRadio::new(&[Some("CW"), Some("CW")], &[]);
        let done = qsy_radio(&radio, dial_for(14_053_615.0), Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [14_053_615.0]);
        assert_eq!(done.note().as_deref(), Some("radio in CW"));
    }

    #[test]
    fn a_band_memory_mode_sets_the_dial_again_for_that_mode() {
        let radio = FakeRadio::new(&[Some("CW"), Some("LSB")], &[Some(14_053_615.0)]);
        let done = qsy_radio(&radio, dial_for(14_053_615.0), Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [14_053_615.0, 14_054_315.0]);
        assert_eq!(done.dial_hz, 14_054_315.0);
        assert_eq!(done.note().as_deref(), Some("radio in LSB"));
    }

    #[test]
    fn a_radio_that_moved_its_dial_on_the_mode_change_is_set_again() {
        // The dial rule is the same in both modes, but the radio moved its
        // dial by the pitch when the mode changed.
        let radio = FakeRadio::new(&[Some("LSB"), Some("CW")], &[Some(14_054_315.0)]);
        let same_rule = |_: Option<&str>| Ok(14_053_615.0);
        let done = qsy_radio(&radio, same_rule, Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [14_053_615.0, 14_053_615.0]);
        assert_eq!(done.dial_hz, 14_053_615.0);
    }

    #[test]
    fn a_mode_change_with_the_dial_in_place_is_one_set() {
        let radio = FakeRadio::new(&[Some("LSB"), Some("CW")], &[Some(14_053_615.0)]);
        let same_rule = |_: Option<&str>| Ok(14_053_615.0);
        qsy_radio(&radio, same_rule, Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [14_053_615.0]);
    }

    #[test]
    fn no_mode_is_one_set_and_no_note() {
        let radio = FakeRadio::new(&[None, None], &[]);
        let done = qsy_radio(&radio, dial_for(7_030_000.0), Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [7_030_000.0]);
        assert_eq!(done.note(), None);
    }
}
