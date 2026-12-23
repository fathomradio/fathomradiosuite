//! When an FT8 or FT4 message goes out.
//!
//! One message takes one period. [`next`] finds the period, [`wait`] waits for
//! it until the operator stops, and [`from_now`] leaves out what should have
//! been sent already. A signal that is joined late still lies where the
//! receiver expects it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::ft::decode::START_S;
use fathomdigital_modes::ft::FtMode;
use serde::Deserialize;

/// Which periods to send in. Two stations take turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    /// Whichever comes first.
    #[default]
    Next,
    /// The first of each pair, from the start of a minute.
    Even,
    Odd,
}

impl Turn {
    /// `next`, `even` or `odd`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "next" => Some(Self::Next),
            "even" => Some(Self::Even),
            "odd" => Some(Self::Odd),
            _ => None,
        }
    }
}

/// How much of its start a signal can go without. The operator sees a message
/// just before the period of the answer begins.
fn latest_ms(mode: FtMode) -> i64 {
    match mode {
        FtMode::Ft8 => 2_500,
        FtMode::Ft4 => 1_000,
    }
}

/// UTC in milliseconds at which the signal of the next `turn` starts. It can
/// be a little in the past, when there is still time to join.
#[must_use]
pub fn next(mode: FtMode, turn: Turn, now_ms: i64) -> i64 {
    let period = i64::from(mode.period_ms());
    let start = (START_S * 1_000.0) as i64;
    // The first period that can still be joined.
    let first = (now_ms - start - latest_ms(mode)).div_euclid(period) + 1;
    let skip = match turn {
        Turn::Next => 0,
        Turn::Even => first.rem_euclid(2),
        Turn::Odd => 1 - first.rem_euclid(2),
    };
    (first + skip) * period + start
}

/// Wait until `now` gives `until_ms`. `false` once `stop` is set.
pub fn wait(until_ms: i64, now: &dyn Fn() -> i64, stop: &AtomicBool) -> bool {
    loop {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let left = until_ms - now();
        if left <= 0 {
            return true;
        }
        thread::sleep(Duration::from_millis(left.min(20) as u64));
    }
}

/// `samples`, which should start at `start_ms`, from what is due at `now_ms`.
///
/// # Errors
///
/// It is too late for this period.
pub fn from_now(
    samples: &[f32],
    rate: SampleRate,
    mode: FtMode,
    start_ms: i64,
    now_ms: i64,
) -> Result<Vec<f32>, String> {
    let late = now_ms - start_ms;
    // Asking the station takes a moment more than `next` counted on.
    if late > latest_ms(mode) + 500 {
        return Err("the radio was ready too late for this period".into());
    }
    let missed = (late.max(0) as f64 * f64::from(rate.hz()) / 1_000.0) as usize;
    let mut left = samples.get(missed..).unwrap_or_default().to_vec();
    if missed > 0 {
        // No click at the cut.
        let ramp = rate.hz() as usize / 100;
        for (n, sample) in left.iter_mut().take(ramp).enumerate() {
            *sample *= n as f32 / ramp as f32;
        }
    }
    Ok(left)
}

#[cfg(test)]
mod tests {
    use std::time::{Instant, SystemTime};

    use fathomdigital_core::ModeEncoder;
    use fathomdigital_modes::ft::decode::PeriodDecoder;
    use fathomdigital_modes::ft::message::CallBook;
    use fathomdigital_modes::ft::FtEncoder;

    use super::*;

    #[test]
    fn a_turn_is_the_next_that_can_still_be_joined() {
        let minute = 29_000_000 * 60_000;
        let at = |mode, turn, now| next(mode, turn, minute + now) - minute;
        for (now, any, even, odd) in [
            (0, 500, 500, 15_500),
            (3_000 - 1, 500, 500, 15_500),
            (3_000, 15_500, 30_500, 15_500),
            (14_600, 15_500, 30_500, 15_500),
            (59_900, 60_500, 60_500, 75_500),
        ] {
            assert_eq!(at(FtMode::Ft8, Turn::Next, now), any, "{now}");
            assert_eq!(at(FtMode::Ft8, Turn::Even, now), even, "{now}");
            assert_eq!(at(FtMode::Ft8, Turn::Odd, now), odd, "{now}");
        }
        assert_eq!(at(FtMode::Ft4, Turn::Next, 1_499), 500);
        assert_eq!(at(FtMode::Ft4, Turn::Next, 1_500), 8_000);
        assert_eq!(at(FtMode::Ft4, Turn::Even, 1_500), 15_500);
    }

    #[test]
    fn a_signal_that_is_joined_late_is_still_read_in_its_place() {
        let rate = SampleRate::HZ_12K;
        for mode in FtMode::ALL {
            let mut period = Vec::new();
            FtEncoder::new(mode, 1_200.0)
                .encode("K1ABC K1ABD R-07", rate, &mut period)
                .unwrap();
            let signal = &period[6_000..];
            let late = latest_ms(mode);
            let sent = from_now(signal, rate, mode, 500, 500 + late).unwrap();
            assert_eq!(sent.len(), signal.len() - 12 * late as usize);
            // Noise 10 dB above the signal over the whole of 6 kHz, which is
            // about -6 dB in 2500 Hz.
            let mut x = 88_172_645_463_325_252u64;
            let mut heard = vec![0.0f32; period.len()];
            let from = heard.len() - sent.len();
            heard[from..].copy_from_slice(&sent);
            for sample in &mut heard {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let noise = x as f64 / u64::MAX as f64 - 0.5;
                *sample += (noise * 3.87) as f32;
            }
            let found = PeriodDecoder::new(mode).decode(&heard, rate, &mut CallBook::default());
            assert_eq!(found.len(), 1, "{mode:?}");
            assert_eq!(found[0].text, "K1ABC K1ABD R-07");
            assert!(found[0].dt_s.abs() < 0.05, "{found:?}");

            assert_eq!(from_now(signal, rate, mode, 500, 200).unwrap(), signal);
            assert!(from_now(signal, rate, mode, 500, 1_001 + late).is_err());
        }
    }

    #[test]
    fn a_wait_ends_on_time_or_when_the_operator_stops() {
        let now = || {
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            now.unwrap().as_millis() as i64
        };
        let stop = AtomicBool::new(false);
        let until = now() + 60;
        assert!(wait(until, &now, &stop));
        assert!((0..50).contains(&(now() - until)));
        let begun = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(50));
                stop.store(true, Ordering::SeqCst);
            });
            assert!(!wait(now() + 60_000, &now, &stop));
        });
        assert!(begun.elapsed() < Duration::from_secs(1));
    }
}
