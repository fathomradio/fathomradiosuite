//! FathomPacket's receive side (catalog id `ax25`): KISS frames from a TNC, AX.25 frames inside
//! them, and APRS reports inside those.
//!
//! Sources:
//! - KISS: "The KISS TNC: A simple Host-to-TNC communications protocol",
//!   Chepponis and Karn, 1987.
//! - AX.25: "AX.25 Link Access Protocol for Amateur Packet Radio", version
//!   2.2, TAPR, 1998.
//! - APRS: "APRS Protocol Reference", version 1.0.1, APRS Working Group,
//!   2000, and version 1.2 draft c, 2024.
//!
//! Nothing here sends. There is no encoder on the receive path, no
//! digipeating and no gating. [`mailbox`] keeps messages and builds the frame
//! for one when the operator sends it. [`kiss::encode`] and
//! [`ax25::Frame::encode`] put that frame, and test fixtures, into bytes.
//! [`audio`] turns frames into tones and back, for signals with no TNC.

pub mod aprs;
pub mod audio;
pub mod ax25;
mod baseband;
mod describe;
mod extra;
pub mod kiss;
pub mod mailbox;
pub mod stations;
mod symbols;

pub(crate) use baseband::shape;

use std::collections::VecDeque;

pub use aprs::{parse_frame, Aprs, AprsError, Message, Object, Position};
pub use ax25::{Address, Ax25Error, Frame, Kind};
pub use describe::describe;
pub use extra::{Extra, Reading, Switch, Telemetry, TelemetryNames, Weather};
pub use kiss::{KissDecoder, KissFrame};
pub use symbols::symbol_name;

/// A digipeated copy of a packet inside this window is a duplicate, as the
/// APRS reference recommends for duplicate checking.
pub const DUPLICATE_WINDOW_MS: i64 = 30_000;

/// What one received frame says.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub heard_at_ms: i64,
    pub port: u8,
    pub frame: Frame,
    /// The frame as it came, without its check sequence.
    pub octets: Vec<u8>,
    /// The APRS decode for a UI frame with no layer 3, otherwise `None`.
    pub aprs: Option<Result<Aprs, AprsError>>,
    /// The same source, destination and information were heard within
    /// [`DUPLICATE_WINDOW_MS`], typically through another digipeater.
    pub duplicate: bool,
}

impl Report {
    /// Who said it and what, with a packet that a gateway passed on opened:
    /// then it is the first sender, not the gateway that was heard.
    #[must_use]
    pub fn said(&self) -> Option<(String, &Aprs)> {
        match self.aprs.as_ref()?.as_ref().ok()? {
            Aprs::ThirdParty { source, report } => Some((source.clone(), report)),
            aprs => Some((self.frame.source.to_string(), aprs)),
        }
    }
}

/// Why a KISS data frame produced no report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub port: u8,
    pub error: Ax25Error,
    /// The frame as it came, without its check sequence.
    pub octets: Vec<u8>,
}

/// Turns a TNC's byte stream into reports.
#[derive(Debug, Default)]
pub struct Receiver {
    kiss: KissDecoder,
    recent: VecDeque<(i64, Vec<u8>)>,
}

impl Receiver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// KISS frames dropped for a bad escape or for length.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.kiss.dropped()
    }

    /// Feed bytes read from the TNC at `now_ms`. TNC parameter frames are
    /// ignored.
    pub fn push(&mut self, bytes: &[u8], now_ms: i64) -> Vec<Result<Report, Unreadable>> {
        self.kiss
            .push(bytes)
            .into_iter()
            .filter(KissFrame::is_data)
            .map(|k| self.frame(k.port, &k.data, now_ms))
            .collect()
    }

    /// Read one AX.25 frame, without its check sequence, heard at `now_ms`.
    ///
    /// # Errors
    ///
    /// [`Unreadable`] when it is not an AX.25 frame.
    pub fn frame(&mut self, port: u8, octets: &[u8], now_ms: i64) -> Result<Report, Unreadable> {
        let frame = Frame::parse(octets).map_err(|error| Unreadable {
            port,
            error,
            octets: octets.to_vec(),
        })?;
        let duplicate = self.seen(&frame, now_ms);
        let aprs = frame
            .is_ui_text()
            .then(|| aprs::parse_frame(&frame.dest.call, &frame.info));
        Ok(Report {
            heard_at_ms: now_ms,
            port,
            frame,
            octets: octets.to_vec(),
            aprs,
            duplicate,
        })
    }

    fn seen(&mut self, frame: &Frame, now_ms: i64) -> bool {
        while self
            .recent
            .front()
            .is_some_and(|(at, _)| now_ms - at > DUPLICATE_WINDOW_MS)
        {
            self.recent.pop_front();
        }
        let mut key = format!("{}>{}:", frame.source, frame.dest).into_bytes();
        key.extend(&frame.info);
        let duplicate = self.recent.iter().any(|(_, k)| *k == key);
        if !duplicate {
            self.recent.push_back((now_ms, key));
        }
        duplicate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(source: &str, path: &[&str], info: &str) -> Vec<u8> {
        let frame = Frame::ui(source, "APZ001", path, info.as_bytes()).unwrap();
        kiss::encode(0, kiss::DATA, &frame.encode())
    }

    #[test]
    fn a_digipeated_copy_is_a_duplicate_until_the_window_passes() {
        let mut rx = Receiver::new();
        let info = "!4130.00N/07300.00W>";
        let first = rx.push(&wire("N0CALL-9", &["WIDE1-1"], info), 0);
        let copy = rx.push(&wire("N0CALL-9", &["WIDE1-1*"], info), 5_000);
        let later = rx.push(&wire("N0CALL-9", &[], info), 40_000);
        let flags: Vec<bool> = [first, copy, later]
            .iter()
            .map(|r| r[0].as_ref().unwrap().duplicate)
            .collect();
        assert_eq!(flags, [false, true, false]);
    }

    #[test]
    fn parameter_frames_are_skipped_and_bad_frames_reported() {
        let mut rx = Receiver::new();
        let mut bytes = kiss::encode(0, 1, &[50]);
        bytes.extend(kiss::encode(3, kiss::DATA, &[0x82, 0x84]));
        bytes.extend(wire("N0CALL", &[], ">ok"));
        let out = rx.push(&bytes, 0);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            Err(Unreadable {
                port: 3,
                error: Ax25Error::Address,
                octets: vec![0x82, 0x84],
            })
        );
        let report = out[1].as_ref().unwrap();
        assert!(matches!(report.aprs, Some(Ok(Aprs::Status { .. }))));
    }

    #[test]
    fn a_connected_mode_frame_is_reported_without_an_aprs_decode() {
        let mut frame = Frame::ui("N0CALL", "N0CALL-1", &[], b"").unwrap();
        frame.control = 0x2F;
        frame.pid = None;
        let out = Receiver::new().push(&kiss::encode(0, 0, &frame.encode()), 0);
        let report = out[0].as_ref().unwrap();
        assert_eq!(
            (report.frame.kind(), report.aprs.is_none()),
            (Kind::U, true)
        );
    }
}
