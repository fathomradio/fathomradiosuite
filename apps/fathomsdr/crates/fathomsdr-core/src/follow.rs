//! Where a receiver has to be tuned for a dial.
//!
//! A capture is worse at its outer edges, where the receiver's own filters
//! fall off, and at its centre, where many receivers make a signal of their
//! own. The frequencies between are planned here. A [`Converter`] is a box
//! before the receiver that moves everything up or down by a fixed amount.

use std::time::Duration;

use crate::live::{LiveRead, LiveSource};
use crate::recording::Datatype;
use crate::samples::Iq;
use crate::ReceiverConfig;

/// The outer 5% on each side are left alone.
const USED: f64 = 0.45;

/// Where to put the centre to hear a passband `width_hz` wide around
/// `dial_hz`: a quarter of the rate above, when there is room for that.
#[must_use]
pub fn beside(dial_hz: f64, width_hz: f64, rate: f64) -> f64 {
    let off = rate / 4.0;
    if width_hz < off && off + width_hz < USED * rate {
        dial_hz + off
    } else {
        dial_hz
    }
}

/// The centre to move to when the receiver's filter reaches the edge of a
/// capture around `center_hz`. None while it is inside, also when the dial
/// passes the centre: moving loses a moment of what is heard.
#[must_use]
pub fn follow(config: &ReceiverConfig, center_hz: f64, rate: f64) -> Option<f64> {
    let (low, high) = config.passband_hz();
    let edge = USED * rate;
    if low >= center_hz - edge && high <= center_hz + edge {
        return None;
    }
    let to = beside(config.dial_hz, config.bandwidth_hz, rate);
    ((to - center_hz).abs() >= 1.0).then_some(to)
}

/// A receiver behind a converter. All frequencies are those on the air.
pub struct Converter {
    inner: Box<dyn LiveSource>,
    shift_hz: f64,
}

impl Converter {
    /// `shift_hz` is how far the converter moves signals: 125 MHz up for
    /// many shortwave converters, and negative for one that moves them down.
    #[must_use]
    pub fn new(inner: Box<dyn LiveSource>, shift_hz: f64) -> Self {
        Self { inner, shift_hz }
    }
}

impl LiveSource for Converter {
    fn sample_rate(&self) -> f64 {
        self.inner.sample_rate()
    }

    fn center_hz(&self) -> f64 {
        self.inner.center_hz() - self.shift_hz
    }

    fn gain_db(&self) -> Option<f64> {
        self.inner.gain_db()
    }

    fn read(&mut self, buf: &mut [Iq], timeout: Duration) -> Result<LiveRead, String> {
        self.inner.read(buf, timeout)
    }

    fn tune(&mut self, center_hz: f64) -> Result<(), String> {
        let to = center_hz + self.shift_hz;
        self.inner
            .tune(to)
            .map_err(|err| format!("{err}. With the converter it would be tuned to {to} Hz"))
    }

    fn set_gain(&mut self, gain_db: Option<f64>) -> Result<(), String> {
        self.inner.set_gain(gain_db)
    }

    fn datatype(&self) -> Datatype {
        self.inner.datatype()
    }

    fn at_once(&self) -> usize {
        self.inner.at_once()
    }

    fn overloaded(&mut self) -> bool {
        self.inner.overloaded()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Demod, TestSource};

    fn config(dial_hz: f64, demod: Demod) -> ReceiverConfig {
        ReceiverConfig {
            dial_hz,
            bandwidth_hz: 3_000.0,
            demod,
            audio_rate_hz: 8_000.0,
        }
    }

    #[test]
    fn a_capture_moves_only_when_the_filter_reaches_its_edge() {
        let at = |dial, demod| follow(&config(dial, demod), 7_100_000.0, 200_000.0);
        // Through the centre and up to 90 kHz on both sides it stays.
        for offset in [-90_000.0, -50.0, 0.0, 2_000.0, 87_000.0] {
            assert_eq!(at(7_100_000.0 + offset, Demod::Usb), None, "{offset}");
        }
        assert_eq!(at(7_190_000.0, Demod::Lsb), None);
        // The same dial, and the filter is on the other side of it.
        assert_eq!(at(7_190_000.0, Demod::Usb), Some(7_240_000.0));
        assert_eq!(at(7_010_000.0, Demod::Lsb), Some(7_060_000.0));
        assert_eq!(at(14_050_000.0, Demod::Usb), Some(14_100_000.0));
        // Where it went it can stay.
        let there = config(7_190_000.0, Demod::Usb);
        assert_eq!(follow(&there, 7_240_000.0, 200_000.0), None);
    }

    #[test]
    fn a_filter_as_wide_as_the_capture_does_not_move_it_for_ever() {
        let wide = config(7_100_000.0, Demod::Am);
        assert_eq!(follow(&wide, 7_101_000.0, 3_000.0), Some(7_100_000.0));
        assert_eq!(follow(&wide, 7_100_000.0, 3_000.0), None);
    }

    #[test]
    fn a_converter_is_heard_at_the_frequency_on_the_air() {
        for shift in [125_000_000.0, -9_750_000_000.0] {
            let on_air = if shift > 0.0 { 7.1e6 } else { 10_489.5e6 };
            let inner = TestSource::new(on_air + shift, 48_000.0);
            let mut source = Converter::new(Box::new(inner), shift);
            assert_eq!(source.center_hz(), on_air);
            source.tune(on_air + 50_000.0).unwrap();
            assert_eq!(source.center_hz(), on_air + 50_000.0);
            assert_eq!(source.inner.center_hz(), on_air + 50_000.0 + shift);
        }
    }
}
