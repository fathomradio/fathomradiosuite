// SPDX-License-Identifier: GPL-2.0-or-later

//! Moving a CAT radio so a station lands where it should.
//!
//! A band change can load the radio's band memory (40 m in LSB, say), and
//! some radios move the dial they report when the mode changes (by the CW
//! pitch between SSB and CW). So the mode is read before the move and again
//! after it, and when it changed the dial is checked and set again for the
//! new mode. Over a network CAT link the new band's mode can take longer
//! than one settle to show, so a move to another band keeps reading the
//! mode for up to about two seconds.
//!
//! [`qsy_radio`] only reads the mode and sets the dial. It never sends PTT
//! or the rigctl `t` command, so passive receive may use it.

use std::time::Duration;

/// How long a radio gets to load its band memory after a band change
/// before its mode is read again.
pub const BAND_MEMORY_SETTLE: Duration = Duration::from_millis(150);

/// A move at least this far, in hertz, can change band and load the band's
/// own mode.
const FAR_MOVE_HZ: f64 = 50_000.0;

/// Mode reads after a far move: one per settle, so about two seconds in all.
const FAR_MOVE_READS: usize = 14;

/// A dial this close to the one wanted is on it, in hertz.
const ON_DIAL_HZ: f64 = 0.5;

/// What a CAT radio can do for a QSY.
pub trait QsyRadio {
    /// The mode read now, not at the last poll. `None` when it cannot be read.
    fn mode_now(&self) -> Option<String>;
    /// The dial read now. `None` when it cannot be read.
    fn dial_now(&self) -> Option<f64> {
        None
    }
    /// The dial from the last poll, without asking the radio. `None` when
    /// unknown, and the move is then taken as a short one.
    fn last_dial(&self) -> Option<f64> {
        None
    }
    /// Set the dial to `hz`.
    ///
    /// # Errors
    ///
    /// The radio refused or did not answer.
    fn set_dial(&self, hz: f64) -> Result<(), String>;
}

/// What a QSY did: the dial set and the radio's mode after it.
#[derive(Clone, Debug, PartialEq)]
pub struct QsyDone {
    /// The dial set last, in hertz.
    pub dial_hz: f64,
    /// The radio's mode after the move, when it could be read.
    pub mode: Option<String>,
    /// The mode changed after the first set, and the dial was set again.
    pub set_again: bool,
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
/// `dial_for` is given the radio's mode, or `None` when it cannot be read.
/// A fixed dial ignores it.
///
/// After the move the mode is read again. A move to another band reads it
/// once per `settle` until it changes and the next read agrees, for up to
/// about two seconds. If it changed, the dial for the new mode is set when it
/// differs from the first one, or when the radio reports a dial other than
/// the one wanted.
///
/// # Errors
///
/// `dial_for` refused the mode, or the radio refused a dial.
pub fn qsy_radio(
    radio: &impl QsyRadio,
    dial_for: impl Fn(Option<&str>) -> Result<f64, String>,
    settle: Duration,
) -> Result<QsyDone, String> {
    let from = radio.last_dial();
    let before = radio.mode_now();
    let dial = dial_for(before.as_deref())?;
    radio.set_dial(dial)?;
    let far = from.is_some_and(|from| (dial - from).abs() >= FAR_MOVE_HZ);
    let after = settled_mode(radio, before.as_deref(), far, settle);
    if after.is_none() || after == before {
        return Ok(QsyDone {
            dial_hz: dial,
            mode: after.or(before),
            set_again: false,
        });
    }
    let wanted = dial_for(after.as_deref())?;
    let rule_moved = (wanted - dial).abs() >= ON_DIAL_HZ;
    let radio_moved = radio
        .dial_now()
        .is_some_and(|now| (now - wanted).abs() >= ON_DIAL_HZ);
    let set_again = rule_moved || radio_moved;
    if set_again {
        radio.set_dial(wanted)?;
    }
    Ok(QsyDone {
        dial_hz: wanted,
        mode: after,
        set_again,
    })
}

/// The radio's mode once it has settled after a move. A short move reads it
/// once. A far one reads until the mode differs from `before` and two reads
/// in a row agree, or the reads run out.
fn settled_mode(
    radio: &impl QsyRadio,
    before: Option<&str>,
    far: bool,
    settle: Duration,
) -> Option<String> {
    let pause = || {
        if !settle.is_zero() {
            std::thread::sleep(settle);
        }
    };
    pause();
    let mut mode = radio.mode_now();
    if !far {
        return mode;
    }
    for _ in 1..FAR_MOVE_READS {
        pause();
        let next = radio.mode_now();
        let changed = mode.is_some() && mode.as_deref() != before;
        if changed && next == mode {
            break;
        }
        if next.is_some() {
            mode = next;
        }
    }
    mode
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
        polled: Option<f64>,
    }

    impl FakeRadio {
        fn new(modes: &[Option<&'static str>], reads: &[Option<f64>]) -> Self {
            Self {
                modes: RefCell::new(modes.iter().rev().copied().collect()),
                reads: RefCell::new(reads.iter().rev().copied().collect()),
                dials: RefCell::new(Vec::new()),
                polled: None,
            }
        }

        /// The dial the last poll saw before the move.
        fn polled_at(mut self, hz: f64) -> Self {
            self.polled = Some(hz);
            self
        }

        fn modes_left(&self) -> usize {
            self.modes.borrow().len()
        }
    }

    impl QsyRadio for FakeRadio {
        fn mode_now(&self) -> Option<String> {
            self.modes.borrow_mut().pop().flatten().map(str::to_string)
        }
        fn dial_now(&self) -> Option<f64> {
            self.reads.borrow_mut().pop().flatten()
        }
        fn last_dial(&self) -> Option<f64> {
            self.polled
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
        assert!(!done.set_again);
    }

    #[test]
    fn a_band_memory_mode_sets_the_dial_again_for_that_mode() {
        let radio = FakeRadio::new(&[Some("CW"), Some("LSB")], &[Some(14_053_615.0)]);
        let done = qsy_radio(&radio, dial_for(14_053_615.0), Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [14_053_615.0, 14_054_315.0]);
        assert_eq!(done.dial_hz, 14_054_315.0);
        assert_eq!(done.note().as_deref(), Some("radio in LSB"));
        assert!(done.set_again);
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

    #[test]
    fn a_band_change_keeps_reading_until_a_late_mode_change_shows() {
        // On 40 m in USB; the 20 m band memory is CW, but over a network
        // link the radio still reports USB at the first read after the move.
        let radio = FakeRadio::new(
            &[Some("USB"), Some("USB"), Some("CW"), Some("CW")],
            &[Some(14_052_915.0)],
        )
        .polled_at(7_025_000.0);
        let done = qsy_radio(&radio, dial_for(14_053_615.0), Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [14_052_915.0, 14_053_615.0]);
        assert_eq!(done.dial_hz, 14_053_615.0);
        assert_eq!(done.mode.as_deref(), Some("CW"));
    }

    #[test]
    fn a_late_band_memory_shift_is_corrected_once() {
        // The first entry is the pre-move mode. Read ten is 1.5 s after QSY.
        for first_cw in [8, 10] {
            let mut modes = vec![Some("USB"); first_cw];
            modes.extend([Some("CW"), Some("CW")]);
            let radio = FakeRadio::new(&modes, &[Some(14_052_915.0)]).polled_at(7_025_000.0);
            let done = qsy_radio(&radio, |_| Ok(14_053_615.0), Duration::ZERO).unwrap();
            assert_eq!(done.mode.as_deref(), Some("CW"));
            assert_eq!(*radio.dials.borrow(), [14_053_615.0, 14_053_615.0]);
        }
    }

    #[test]
    fn a_band_change_with_no_mode_change_uses_the_full_window() {
        let modes = [Some("CW"); 1 + FAR_MOVE_READS + 2];
        let radio = FakeRadio::new(&modes, &[]).polled_at(7_025_000.0);
        let done = qsy_radio(&radio, dial_for(14_053_615.0), Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [14_053_615.0]);
        assert_eq!(done.mode.as_deref(), Some("CW"));
        assert_eq!(
            radio.modes_left(),
            2,
            "one read before and {FAR_MOVE_READS} after"
        );
    }

    #[test]
    fn a_band_change_stops_reading_once_the_new_mode_repeats() {
        let radio = FakeRadio::new(
            &[Some("USB"), Some("CW"), Some("CW"), Some("CW"), Some("CW")],
            &[Some(14_052_915.0)],
        )
        .polled_at(7_025_000.0);
        qsy_radio(&radio, dial_for(14_053_615.0), Duration::ZERO).unwrap();
        assert_eq!(radio.modes_left(), 2);
    }

    #[test]
    fn a_move_inside_the_band_reads_the_mode_once() {
        let radio =
            FakeRadio::new(&[Some("CW"), Some("CW"), Some("LSB")], &[]).polled_at(14_030_000.0);
        let done = qsy_radio(&radio, dial_for(14_053_615.0), Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [14_053_615.0]);
        assert_eq!(radio.modes_left(), 1);
        assert_eq!(done.mode.as_deref(), Some("CW"));
    }

    #[test]
    fn a_fixed_dial_is_set_as_is_in_any_mode() {
        // A band button sends the dial from the band memory: no mode rule.
        let radio = FakeRadio::new(
            &[Some("USB"), Some("USB"), Some("CW"), Some("CW")],
            &[Some(14_053_615.0)],
        )
        .polled_at(7_025_000.0);
        let done = qsy_radio(&radio, |_| Ok(14_053_615.0), Duration::ZERO).unwrap();
        assert_eq!(*radio.dials.borrow(), [14_053_615.0]);
        assert_eq!(done.dial_hz, 14_053_615.0);
        assert_eq!(done.note().as_deref(), Some("radio in CW"));
    }
}
