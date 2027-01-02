//! What the radio's dial does between two steps, and who moved it.

use std::time::{Duration, Instant};

use fathom_ipc::TrackingStep;

/// A step that the radio has not shown by then is sent again.
const LANDS_WITHIN: Duration = Duration::from_secs(2);

/// The receiver's dial. A dial that is neither where a step came from nor
/// where it was going has been turned by the operator.
#[derive(Debug)]
pub(crate) struct Dial {
    /// The last dial the station read.
    read: Option<u64>,
    /// Where it stood after the last step. None before the first one.
    held: Option<u64>,
    /// A step on its way: from, to and when it was sent.
    sent: Option<(u64, u64, Instant)>,
    /// How far from a step the radio may land, because it rounds.
    rounds_hz: u64,
    /// Where it should go next.
    want: Option<u64>,
}

impl Dial {
    pub(crate) fn new(rounds_hz: u64) -> Self {
        Self {
            read: None,
            held: None,
            sent: None,
            rounds_hz: rounds_hz.max(TrackingStep::SAME_DIAL_HZ),
            want: None,
        }
    }

    /// A dial the station cannot read before it has set it once. The first
    /// step comes from 0.
    pub(crate) fn unknown(rounds_hz: u64) -> Self {
        Self {
            read: Some(0),
            ..Self::new(rounds_hz)
        }
    }

    pub(crate) fn read(&self) -> Option<u64> {
        self.read
    }

    /// The station has read the dial. True when the operator has turned it.
    pub(crate) fn seen(&mut self, hz: u64) -> bool {
        if hz == 0 {
            return false;
        }
        self.read = Some(hz);
        let same = |a: u64, within: u64| a.abs_diff(hz) <= within;
        let moved = match (self.sent, self.held) {
            (Some((_, to, _)), _) if same(to, self.rounds_hz) => false,
            // Not there yet.
            (Some((from, ..)), _) if same(from, TrackingStep::SAME_DIAL_HZ) => return false,
            (Some(_), _) => true,
            (None, Some(held)) => !same(held, TrackingStep::SAME_DIAL_HZ),
            // Before the first step it is the operator's own.
            (None, None) => return false,
        };
        self.sent = None;
        self.held = Some(hz);
        if moved {
            self.want = None;
        }
        moved
    }

    pub(crate) fn want(&mut self, hz: u64) {
        self.want = Some(hz);
    }

    /// The step to send now, from where to where.
    pub(crate) fn next(&mut self, now: Instant) -> Option<(u64, u64)> {
        if let Some((_, to, at)) = self.sent {
            if now.saturating_duration_since(at) < LANDS_WITHIN {
                return None;
            }
            // The transmitter was keyed, or the radio rounded to where it was.
            self.sent = None;
            self.want = self.want.or(Some(to));
        }
        let from = self.read?;
        let to = self.want.take()?;
        self.sent = Some((from, to, now));
        Some((from, to))
    }

    /// No step was ever taken by the radio.
    pub(crate) fn untouched(&self) -> bool {
        self.held.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_that_lands_is_not_the_operator() {
        let t = Instant::now();
        let mut dial = Dial::new(0);
        assert!(!dial.seen(145_000_000));
        // The operator's own tuning before the first step means nothing.
        assert!(!dial.seen(145_100_000));
        dial.want(145_800_000);
        assert_eq!(dial.next(t), Some((145_100_000, 145_800_000)));
        assert_eq!(dial.next(t), None);
        assert!(!dial.seen(145_100_000));
        assert!(!dial.seen(145_800_010));
        assert!(!dial.seen(145_800_010));
        assert!(dial.seen(145_801_000));
    }

    #[test]
    fn a_dial_turned_while_a_step_is_under_way_is_the_operators() {
        let t = Instant::now();
        let mut dial = Dial::new(0);
        dial.seen(100_000);
        dial.want(200_000);
        dial.next(t);
        dial.seen(200_000);
        dial.want(199_900);
        assert_eq!(dial.next(t), Some((200_000, 199_900)));
        assert!(dial.seen(200_500));
        assert_eq!(dial.next(t), None);
    }

    #[test]
    fn a_step_that_was_held_back_is_sent_again() {
        let t = Instant::now();
        let mut dial = Dial::new(0);
        dial.seen(100_000);
        dial.want(200_000);
        dial.next(t);
        let later = t + LANDS_WITHIN;
        assert_eq!(dial.next(later), Some((100_000, 200_000)));
        // A newer target replaces the one that never arrived.
        dial.want(199_000);
        assert_eq!(dial.next(later + LANDS_WITHIN), Some((100_000, 199_000)));
    }

    #[test]
    fn an_fm_radio_may_round() {
        let t = Instant::now();
        let mut dial = Dial::new(5_000);
        dial.seen(145_000_000);
        dial.want(145_803_300);
        dial.next(t);
        assert!(!dial.seen(145_805_000));
        assert!(dial.seen(145_810_000));
    }
}
