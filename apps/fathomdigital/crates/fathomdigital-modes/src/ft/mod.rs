//! FT8 and FT4: short exchanges in fixed periods, readable far below the noise.
//!
//! Written from "The FT4 and FT8 Communication Protocols" by Franke,
//! Somerville and Taylor, QEX July/August 2020, and from the tables and
//! example programs of `ft4_ft8_protocols.tgz`, which the article refers to
//! and which its authors placed in the public domain.
//!
//! The article asks for two things in return for the names. The definitions
//! are kept to exactly, and no contact is made without an operator.
//!
//! [`decode::PeriodDecoder`] reads a whole period at once and
//! [`periods::Periods`] cuts live audio into them. [`FtDecoder`] and
//! [`FtEncoder`] are the same behind the traits every mode has. Those have no
//! clock, so there a period starts with the first sample.

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

mod code;
pub mod decode;
pub mod exchange;
pub mod known;
pub mod message;
pub mod periods;
mod tables;
mod wave;

use decode::{PeriodDecoder, START_S};
use message::CallBook;
use periods::Periods;
pub use wave::{tones, waveform, FtMode};

/// Height of what [`FtEncoder`] makes.
const LEVEL: f32 = 0.5;

/// Lowest tone unless another is asked for, in audio hertz.
pub const USUAL_HZ: f64 = 1_500.0;

/// Reads period after period, the first starting with the first sample.
pub struct FtDecoder {
    decoder: PeriodDecoder,
    periods: Periods,
    calls: CallBook,
    heard: u64,
}

impl FtDecoder {
    #[must_use]
    pub fn new(mode: FtMode) -> Self {
        Self {
            decoder: PeriodDecoder::new(mode),
            periods: Periods::new(mode),
            calls: CallBook::default(),
            heard: 0,
        }
    }
}

impl ModeDecoder for FtDecoder {
    fn info(&self) -> ModeInfo {
        crate::mode(self.decoder.mode().id()).expect("both modes are in the catalog")
    }

    fn reset(&mut self) {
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
                let found = self.decoder.decode(&period.audio, rate, &mut self.calls);
                out.extend(found.into_iter().map(|decode| DecodeEvent {
                    mode_id: self.decoder.mode().id().into(),
                    text: decode.text,
                    snr_db: Some(decode.snr_db),
                    offset_hz: Some(decode.freq_hz),
                }));
            }
        }
        Ok(())
    }
}

/// Makes the audio of one whole period for each message.
pub struct FtEncoder {
    mode: FtMode,
    base_hz: f64,
}

impl FtEncoder {
    /// `base_hz` is where the lowest tone goes.
    #[must_use]
    pub fn new(mode: FtMode, base_hz: f64) -> Self {
        Self { mode, base_hz }
    }

    /// The signal alone, without the silence around it.
    ///
    /// # Errors
    ///
    /// The text does not fit in a message.
    pub fn signal(&self, text: &str, rate: SampleRate) -> Result<Vec<f32>, ModeError> {
        let message = message::pack(text).map_err(|e| ModeError::Message(e.to_string()))?;
        let tones = tones(self.mode, message);
        let mut signal = waveform(self.mode, &tones, self.base_hz, f64::from(rate.hz()));
        signal.iter_mut().for_each(|sample| *sample *= LEVEL);
        Ok(signal)
    }
}

impl ModeEncoder for FtEncoder {
    fn info(&self) -> ModeInfo {
        crate::mode(self.mode.id()).expect("both modes are in the catalog")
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
        let whole = (f64::from(self.mode.period_ms()) / 1_000.0 * hz) as usize;
        out.resize(from + (START_S * hz) as usize, 0.0);
        out.extend(signal);
        out.resize(from + whole, 0.0);
        Ok(())
    }
}
