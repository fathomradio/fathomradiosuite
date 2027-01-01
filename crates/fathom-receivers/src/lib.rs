//! SDR receivers that the apps read.
//!
//! Each is a [`LiveSource`]: opened and tuned by the operator's wish, then
//! read until it is dropped. There is nothing here to transmit with.
//!
//! - `kiwi`: a KiwiSDR over the network, one channel of it
//! - `soapy`: whatever SoapySDR has a driver for, in a build with that library

use std::time::Duration;

#[cfg(feature = "kiwi")]
pub mod kiwi;
#[cfg(feature = "made-up")]
pub mod made_up;
#[cfg(feature = "soapy")]
pub mod soapy;
#[cfg(feature = "kiwi")]
mod steady;
#[cfg(feature = "supply")]
mod supply;

#[cfg(feature = "kiwi")]
pub use kiwi::KiwiSource;
#[cfg(feature = "supply")]
pub use supply::Supply;

/// One complex sample, I then Q, scaled so full scale is about ±1.
pub type Iq = [f32; 2];

/// The type a receiver has its samples in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Native {
    /// Unsigned 8 bit, around 127.5.
    U8,
    I8,
    I16,
    F32,
}

/// What one read gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveRead {
    /// This many samples, at the start of the buffer.
    Samples(usize),
    /// None within the time allowed.
    Nothing,
    /// The driver dropped samples since the last read.
    Lost,
}

/// A receiver that has been opened and set up.
pub trait LiveSource: Send {
    /// Complex samples per second.
    fn sample_rate(&self) -> f64;

    /// RF centre, Hz. It may change by itself when a radio is tuned at its
    /// own dial; that starts a new epoch as [`tune`](Self::tune) does.
    fn center_hz(&self) -> f64;

    /// Gain, dB, unless the receiver sets it itself.
    fn gain_db(&self) -> Option<f64>;

    /// Wait at most `timeout` for samples.
    ///
    /// # Errors
    ///
    /// The receiver failed or was removed.
    fn read(&mut self, buf: &mut [Iq], timeout: Duration) -> Result<LiveRead, String>;

    /// Change the centre.
    ///
    /// # Errors
    ///
    /// The receiver cannot tune there. It stays where it is and goes on.
    fn tune(&mut self, center_hz: f64) -> Result<(), String>;

    /// Change the gain, or let the receiver set it itself.
    ///
    /// # Errors
    ///
    /// The receiver cannot do that. It stays as it is and goes on.
    fn set_gain(&mut self, gain_db: Option<f64>) -> Result<(), String>;

    /// The smallest type that holds every value the receiver can give.
    fn native(&self) -> Native;

    /// How many samples a driver hands over at once, when that takes a good
    /// part of the time a tuner settles in. So many may still be from before a change.
    fn at_once(&self) -> usize {
        0
    }

    /// Whether the receiver said, since this was last asked, that it was
    /// overloaded. Only for one that says so beside its samples.
    fn overloaded(&mut self) -> bool {
        false
    }
}
