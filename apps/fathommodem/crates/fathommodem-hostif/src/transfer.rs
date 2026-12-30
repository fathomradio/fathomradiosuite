// SPDX-License-Identifier: GPL-2.0-or-later

//! Transfer reports for activity views.
//!
//! A [`Transfer`] says how one transfer is going: which station it is
//! with, which way it goes, how far it has got and how the link is doing.
//! It never carries the data, message text or file name, so a station
//! timeline or map can show it without seeing what was sent.
//!
//! The native API sends each report as a `transfer` event, schema
//! [`SCHEMA`]:
//!
//! | field       | value                                                        |
//! |-------------|--------------------------------------------------------------|
//! | `schema`    | `2`; a later schema adds fields and never changes these      |
//! | `transfer`  | opaque ID, stable for the life of the transfer               |
//! | `kind`      | `session` or `broadcast`                                     |
//! | `direction` | `send` or `receive`                                          |
//! | `station`   | this station's callsign                                      |
//! | `peer`      | the other station's call, `*` for a broadcast sent to all, or absent when unknown |
//! | `state`     | see [`TransferState`]                                        |
//! | `bytes`     | bytes done so far                                            |
//! | `total`     | bytes in all, when known                                     |
//! | `retries`   | data bursts sent again for want of an acknowledgement        |
//! | `snr_db`    | SNR of the last frame heard on this transfer, when any       |
//! | `mode`      | data mode in use in a session, when known                    |
//! | `failed`    | codewords heard on this transfer that did not decode         |
//! | `at_ms`     | the engine clock, in milliseconds, at the report             |
//! | `utc_ms`    | wall-clock UTC, Unix milliseconds, when the host interface passed the report on; absent when the host has no clock (schema 2) |
//!
//! Schema 2 adds `utc_ms`, and reports a session `queued` as soon as it
//! is asked for, under the ID it keeps once it connects. Schema 1 reported
//! a session first when it connected.
//!
//! A broadcast's ID is derived from its file ID, so the sender and every
//! receiver use the same ID, and so does a receiver that restarted from a
//! checkpoint. A session's ID is local to the station and gets a `-tx` or
//! `-rx` suffix for each direction.
//!
//! A sender that finishes a broadcast reports `sent`, never `delivered`:
//! it cannot know which stations heard it.

use fathommodem_link::Callsign;

use crate::engine::Addressee;
use crate::json::Value;

/// The schema version in every `transfer` event.
pub const SCHEMA: u64 = 2;

/// What kind of transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferKind {
    /// Acknowledged data in a session with one station.
    Session,
    /// A file sent to every station, without acknowledgement.
    Broadcast,
}

/// Which way the data goes, seen from this station.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// This station sends.
    Send,
    /// This station receives.
    Receive,
}

/// Where a transfer has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferState {
    /// Accepted, waiting for the channel.
    Queued,
    /// Data is going out.
    Transmitting,
    /// A broadcast has gone out in full. Nobody confirmed it.
    Sent,
    /// The other station confirmed every byte of a session.
    Delivered,
    /// Data is arriving.
    Receiving,
    /// A session ended normally with this data received. Each frame was
    /// checked, but there is no digest of the whole.
    Received,
    /// A broadcast file arrived and matched its file ID and checksum.
    Verified,
    /// A broadcast file arrived but failed its checks. Nothing was
    /// passed on.
    Rejected,
    /// The transfer stopped early: aborted, failed or the link was lost.
    Interrupted,
}

impl TransferState {
    /// The word in the `state` field.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Transmitting => "transmitting",
            Self::Sent => "sent",
            Self::Delivered => "delivered",
            Self::Receiving => "receiving",
            Self::Received => "received",
            Self::Verified => "verified",
            Self::Rejected => "rejected",
            Self::Interrupted => "interrupted",
        }
    }

    /// Whether no further report follows for this transfer.
    #[must_use]
    pub fn is_final(self) -> bool {
        !matches!(self, Self::Queued | Self::Transmitting | Self::Receiving)
    }
}

/// How one transfer is going.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    /// Opaque ID, stable for the life of the transfer.
    pub id: String,
    /// Session or broadcast.
    pub kind: TransferKind,
    /// Send or receive.
    pub direction: Direction,
    /// This station.
    pub station: Callsign,
    /// The other station, or everyone for a broadcast this station sends.
    /// A received broadcast names the sending station as the file gives
    /// it.
    pub peer: Peer,
    /// Where it has got to.
    pub state: TransferState,
    /// Bytes done so far.
    pub bytes: u64,
    /// Bytes in all, when known.
    pub total: Option<u64>,
    /// Data bursts sent again for want of an acknowledgement.
    pub retries: u64,
    /// SNR of the last frame heard on this transfer, in tenths of a dB.
    pub snr_tenth_db: Option<i32>,
    /// Data mode in use, in a session.
    pub mode: Option<u8>,
    /// Codewords heard on this transfer that did not decode.
    pub failed: u64,
    /// Engine clock at the report, in milliseconds.
    pub at_ms: u64,
    /// Wall-clock UTC, Unix milliseconds. The engine has no clock and
    /// leaves it `None`; the host interface fills it in when it passes the
    /// report on.
    pub utc_ms: Option<u64>,
}

/// The other end of a transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Peer {
    /// A station.
    Station(Addressee),
    /// The station a broadcast file names. It is not checked as a
    /// callsign, because the file only claims it.
    Named(String),
    /// Not known, such as for a file that failed its checks. The `peer`
    /// field is left out.
    Unknown,
}

impl Peer {
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Station(a) => Some(a.as_str()),
            Self::Named(name) => Some(name),
            Self::Unknown => None,
        }
    }
}

/// The ID of a broadcast with file ID `file_id`.
#[must_use]
pub fn broadcast_id(file_id: u32) -> String {
    format!("b{file_id:08x}")
}

impl Transfer {
    /// The event fields, without `event` and `id`.
    #[must_use]
    pub fn fields(&self) -> Vec<(String, Value)> {
        let mut f: Vec<(String, Value)> = vec![
            ("schema".into(), SCHEMA.into()),
            ("transfer".into(), self.id.as_str().into()),
            (
                "kind".into(),
                match self.kind {
                    TransferKind::Session => "session",
                    TransferKind::Broadcast => "broadcast",
                }
                .into(),
            ),
            (
                "direction".into(),
                match self.direction {
                    Direction::Send => "send",
                    Direction::Receive => "receive",
                }
                .into(),
            ),
            ("station".into(), self.station.as_str().into()),
        ];
        if let Some(peer) = self.peer.as_str() {
            f.push(("peer".into(), peer.into()));
        }
        f.push(("state".into(), self.state.word().into()));
        f.push(("bytes".into(), self.bytes.into()));
        if let Some(total) = self.total {
            f.push(("total".into(), total.into()));
        }
        f.push(("retries".into(), self.retries.into()));
        if let Some(tenths) = self.snr_tenth_db {
            f.push(("snr_db".into(), (f64::from(tenths) / 10.0).into()));
        }
        if let Some(mode) = self.mode {
            f.push(("mode".into(), u64::from(mode).into()));
        }
        f.push(("failed".into(), self.failed.into()));
        f.push(("at_ms".into(), self.at_ms.into()));
        if let Some(utc) = self.utc_ms {
            f.push(("utc_ms".into(), utc.into()));
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::{broadcast_id, Direction, Peer, Transfer, TransferKind, TransferState};
    use crate::engine::Addressee;
    use crate::json::Value;
    use fathommodem_link::Callsign;

    fn sample() -> Transfer {
        Transfer {
            id: "s3-tx".into(),
            kind: TransferKind::Session,
            direction: Direction::Send,
            station: Callsign::new("N0CALL").unwrap(),
            peer: Peer::Station(Addressee::Station(Callsign::new("K1AMXT").unwrap())),
            state: TransferState::Transmitting,
            bytes: 500,
            total: Some(1500),
            retries: 2,
            snr_tenth_db: Some(-35),
            mode: Some(4),
            failed: 1,
            at_ms: 12_000,
            utc_ms: Some(1_766_000_000_000),
        }
    }

    fn line(t: &Transfer) -> String {
        let mut all = vec![("event".to_string(), Value::from("transfer"))];
        all.extend(t.fields());
        Value::Object(all).to_json()
    }

    #[test]
    fn a_report_has_every_field_in_order() {
        assert_eq!(
            line(&sample()),
            r#"{"event":"transfer","schema":2,"transfer":"s3-tx","kind":"session","direction":"send","station":"N0CALL","peer":"K1AMXT","state":"transmitting","bytes":500,"total":1500,"retries":2,"snr_db":-3.5,"mode":4,"failed":1,"at_ms":12000,"utc_ms":1766000000000}"#
        );
    }

    #[test]
    fn unknown_values_are_left_out() {
        let t = Transfer {
            id: broadcast_id(0x00ab_cdef),
            kind: TransferKind::Broadcast,
            direction: Direction::Receive,
            peer: Peer::Unknown,
            state: TransferState::Rejected,
            bytes: 0,
            total: None,
            retries: 0,
            snr_tenth_db: None,
            mode: None,
            utc_ms: None,
            ..sample()
        };
        assert_eq!(
            line(&t),
            r#"{"event":"transfer","schema":2,"transfer":"b00abcdef","kind":"broadcast","direction":"receive","station":"N0CALL","state":"rejected","bytes":0,"retries":0,"failed":1,"at_ms":12000}"#
        );
        let all = Transfer {
            peer: Peer::Station(Addressee::All),
            ..t
        };
        assert!(line(&all).contains(r#""peer":"*""#));
    }

    #[test]
    fn only_progress_states_are_followed_by_more() {
        use TransferState::*;
        for state in [Queued, Transmitting, Receiving] {
            assert!(!state.is_final(), "{state:?}");
        }
        for state in [Sent, Delivered, Received, Verified, Rejected, Interrupted] {
            assert!(state.is_final(), "{state:?}");
        }
    }
}
