//! WSPR: a call, a square and a power in two minutes, to see how far a few
//! milliwatts go.
//!
//! Written from "The WSPR Coding Process" by Andy Talbot (June 2009), which
//! gives the messages, the code and the tones, and from the specifications of
//! WSPR on the pages of the ARRL, which give the times.
//!
//! The description leaves out the messages for calls with an addition and for
//! squares of six characters. [`message`] names where those come from.
//!
//! [`decode::PeriodDecoder`] reads a whole period at once. [`WsprDecoder`] and
//! [`WsprEncoder`] are the same behind the traits every mode has. Those have
//! no clock, so there a period starts with the first sample.

use std::f64::consts::{PI, TAU};

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

mod code;
pub mod decode;
pub mod message;

use crate::ft::periods::{Periods, Timing};
pub use code::{tones, SYMBOLS};
use decode::PeriodDecoder;

/// Periods start on every even minute.
pub const PERIOD_MS: u32 = 120_000;
/// When a transmission starts in its period.
pub const START_S: f64 = 2.0;
/// Length of a tone, which is also one over the tone spacing.
pub const SYMBOL_S: f64 = 8_192.0 / 12_000.0;
/// Middle of the 200 Hz that are used, in audio hertz.
pub const USUAL_HZ: f64 = 1_500.0;

/// Later than usual that a signal can start and still be heard to its end.
const LATE_S: f64 = 2.5;
/// Height of what [`WsprEncoder`] makes.
const LEVEL: f64 = 0.5;
/// How long the level takes to rise and fall at the ends.
const EDGE_S: f64 = 0.02;

/// How long a transmission is on the air.
#[must_use]
pub fn length_s() -> f64 {
    SYMBOLS as f64 * SYMBOL_S
}

/// How live audio is cut into periods.
#[must_use]
pub fn timing() -> Timing {
    Timing {
        period_ms: PERIOD_MS,
        listened_s: START_S + length_s() + LATE_S,
    }
}

/// A transmission around `centre_hz`, with height 1.
#[must_use]
pub fn waveform(tones: &[u8; SYMBOLS], centre_hz: f64, rate: f64) -> Vec<f32> {
    let symbol = SYMBOL_S * rate;
    let total = (length_s() * rate).round() as usize;
    let edge = EDGE_S * rate;
    let mut phase = 0.0_f64;
    (0..total)
        .map(|n| {
            let tone = tones[((n as f64 / symbol) as usize).min(SYMBOLS - 1)];
            let near = ((n.min(total - 1 - n) as f64 + 0.5) / edge).min(1.0);
            let sample = (near * PI / 2.0).sin().powi(2) * phase.sin();
            let hz = centre_hz + (f64::from(tone) - 1.5) / SYMBOL_S;
            phase = (phase + TAU * hz / rate) % TAU;
            sample as f32
        })
        .collect()
}

/// Reads period after period, the first starting with the first sample.
pub struct WsprDecoder {
    decoder: PeriodDecoder,
    periods: Periods,
    heard: u64,
}

impl Default for WsprDecoder {
    fn default() -> Self {
        Self {
            decoder: PeriodDecoder::default(),
            periods: Periods::timed(timing()),
            heard: 0,
        }
    }
}

impl ModeDecoder for WsprDecoder {
    fn info(&self) -> ModeInfo {
        crate::mode("wspr").expect("the mode is in the catalog")
    }

    fn reset(&mut self) {
        self.decoder.forget();
        self.periods.reset();
        self.heard = 0;
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        // In pieces, so that the clock made up from their number stays close.
        for piece in samples.chunks(rate.hz() as usize / 10 + 1) {
            self.heard += piece.len() as u64;
            let now = (self.heard * 1_000).div_ceil(u64::from(rate.hz()));
            for period in self.periods.push(piece, rate, now as i64) {
                let found = self.decoder.decode(&period.audio, rate);
                out.extend(found.into_iter().map(|decode| DecodeEvent {
                    mode_id: "wspr".into(),
                    text: decode.text,
                    snr_db: Some(decode.snr_db),
                    offset_hz: Some(decode.freq_hz as f32),
                }));
            }
        }
        Ok(())
    }
}

/// Makes the audio of one whole period for each message.
#[derive(Clone, Copy, Debug)]
pub struct WsprEncoder {
    centre_hz: f64,
}

impl WsprEncoder {
    /// `centre_hz` is halfway between the lowest and the highest tone.
    #[must_use]
    pub fn new(centre_hz: f64) -> Self {
        Self { centre_hz }
    }

    /// The message without the silence around it. It belongs [`START_S`] into
    /// a period.
    ///
    /// # Errors
    ///
    /// The place is outside the audio, or the text is no message.
    pub fn signal(&self, text: &str, rate: SampleRate) -> Result<Vec<f32>, ModeError> {
        let hz = f64::from(rate.hz());
        if !(self.centre_hz > 10.0 && self.centre_hz < hz * 0.45) {
            return Err(ModeError::Invalid(
                "the signal is outside the audio at this sample rate",
            ));
        }
        let message = message::pack(text).map_err(|e| ModeError::Message(e.to_string()))?;
        let mut signal = waveform(&tones(message), self.centre_hz, hz);
        signal.iter_mut().for_each(|sample| *sample *= LEVEL as f32);
        Ok(signal)
    }
}

impl Default for WsprEncoder {
    fn default() -> Self {
        Self::new(USUAL_HZ)
    }
}

impl ModeEncoder for WsprEncoder {
    fn info(&self) -> ModeInfo {
        crate::mode("wspr").expect("the mode is in the catalog")
    }

    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        let hz = f64::from(rate.hz());
        let signal = self.signal(text, rate)?;
        let from = out.len();
        let whole = (f64::from(PERIOD_MS) / 1_000.0 * hz) as usize;
        out.resize(from + (START_S * hz) as usize, 0.0);
        out.extend(signal);
        out.resize(from + whole, 0.0);
        Ok(())
    }
}
