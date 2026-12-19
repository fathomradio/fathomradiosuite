// SPDX-License-Identifier: MIT

//! Who owns the radio, and the in-process bus used when no daemon is running.
//!
//! [`RigHub::claim`] grants ownership. A second peer is [`IpcError::RadioBusy`].
//! [`RigHub::update`] rejects a snapshot from anyone else. [`RigHub::queue_qsy`]
//! records a tune request without changing the owner. [`Bus`] delivers cloned
//! events to in-process subscribers.

use std::sync::mpsc::{self, Receiver, Sender};

use serde::{Deserialize, Serialize};

use crate::{IpcError, SuiteEvent, SuitePeer};

/// Dial, mode, and split published by the radio owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RigSnapshot {
    /// Peer that owns the radio.
    pub owner: SuitePeer,
    /// Dial frequency in hertz.
    pub freq_hz: u64,
    /// Mode token.
    pub mode: String,
    /// Short radio name, such as `rigctld` or `none`.
    pub radio: String,
    /// Split is on.
    pub split: bool,
    /// Transmit frequency in hertz. Zero when split is off.
    pub tx_freq_hz: u64,
    /// Passband in hertz.
    pub passband_hz: i32,
}

impl Default for RigSnapshot {
    fn default() -> Self {
        Self {
            owner: SuitePeer::Station,
            freq_hz: 0,
            mode: String::new(),
            radio: "none".into(),
            split: false,
            tx_freq_hz: 0,
            passband_hz: 0,
        }
    }
}

/// A tune request. It does not by itself change the snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QsyRequest {
    /// Dial frequency in hertz.
    pub freq_hz: u64,
    /// Mode, when the request includes one.
    pub mode: Option<String>,
    /// Callsign the operator is moving to.
    pub call: String,
}

/// One spot on the bus.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpotNotice {
    /// Spotted callsign.
    pub call: String,
    /// Frequency in hertz.
    pub freq_hz: u64,
    /// Mode token.
    pub mode: String,
    /// Signal report. Zero when the spot has none.
    pub snr: i32,
    /// Grid. Empty when unknown.
    pub grid: String,
    /// Free text.
    pub comment: String,
    /// Who published it.
    pub peer: SuitePeer,
    /// Stable ID from the publisher, the same on every retry or replay
    /// (station API 1.2). Empty from 1.0 and 1.1 peers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub event_id: String,
    /// UTC of the observation or contact, milliseconds since 1970 (station
    /// API 1.2). `None` from 1.0 and 1.1 peers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_ms: Option<i64>,
}

/// A contact notice. `adif` is the lossless record when the sender has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QsoNotice {
    /// Worked callsign.
    pub call: String,
    /// Frequency in hertz.
    pub freq_hz: u64,
    /// Mode token.
    pub mode: String,
    /// Grid. Empty when unknown.
    pub grid: String,
    /// UTC `YYYYMMDD HHMMSS`.
    pub time_on: String,
    /// Report sent.
    pub rst_sent: String,
    /// Report received.
    pub rst_rcvd: String,
    /// ADIF record, or empty.
    pub adif: String,
    /// Stable ID from the publisher, the same on every retry or replay
    /// (station API 1.2). Empty from 1.0 and 1.1 peers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub event_id: String,
    /// UTC of the observation or contact, milliseconds since 1970 (station
    /// API 1.2). `None` from 1.0 and 1.1 peers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_ms: Option<i64>,
}

/// Which way an audio device runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioDirection {
    /// Samples into the suite.
    Capture,
    /// Samples out to the radio or the speaker.
    Playback,
}

/// Parameters of an open audio stream. The samples are not on the bus.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioMeta {
    /// Device name.
    pub device: String,
    /// Capture or playback.
    pub direction: AudioDirection,
    /// Frames per second.
    pub sample_rate_hz: u32,
    /// Channels in one frame.
    pub channels: u16,
    /// Sample format, such as `f32`.
    pub sample_format: String,
}

/// Which peer currently owns the radio.
#[derive(Debug, Default)]
pub struct RigHub {
    owner: Option<SuitePeer>,
    last: Option<RigSnapshot>,
    pending: Option<QsyRequest>,
}

impl RigHub {
    /// An empty hub. Nobody owns the radio.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The current owner.
    #[must_use]
    pub fn owner(&self) -> Option<SuitePeer> {
        self.owner
    }

    /// The last snapshot the owner published.
    #[must_use]
    pub fn last(&self) -> Option<&RigSnapshot> {
        self.last.as_ref()
    }

    /// The tune request waiting for the owner, if there is one.
    #[must_use]
    pub fn pending_qsy(&self) -> Option<&QsyRequest> {
        self.pending.as_ref()
    }

    /// Grant `peer` the radio.
    ///
    /// The current owner may claim again. Any other peer is refused.
    ///
    /// # Errors
    ///
    /// [`IpcError::RadioBusy`] when another peer already owns it.
    pub fn claim(&mut self, peer: SuitePeer) -> Result<(), IpcError> {
        if let Some(owner) = self.owner {
            if owner != peer {
                return Err(IpcError::RadioBusy {
                    owner: owner.as_str().into(),
                    peer: peer.as_str().into(),
                });
            }
        }
        self.owner = Some(peer);
        Ok(())
    }

    /// Drop the claim when `peer` is the owner. Anyone else is ignored.
    pub fn release(&mut self, peer: SuitePeer) {
        if self.owner == Some(peer) {
            self.owner = None;
        }
    }

    /// Store `snapshot` when its owner is the current owner.
    ///
    /// # Errors
    ///
    /// [`IpcError::NotOwner`] when `snapshot.owner` is not the current owner.
    pub fn update(&mut self, snapshot: RigSnapshot) -> Result<(), IpcError> {
        if self.owner != Some(snapshot.owner) {
            return Err(IpcError::NotOwner);
        }
        self.last = Some(snapshot);
        Ok(())
    }

    /// Remember a tune request. This does not change the snapshot or the owner.
    pub fn queue_qsy(&mut self, request: QsyRequest) {
        self.pending = Some(request);
    }

    /// Take the pending tune request.
    #[must_use]
    pub fn take_qsy(&mut self) -> Option<QsyRequest> {
        self.pending.take()
    }
}

/// In-process stand-in for the socket. Subscribers receive cloned events.
#[derive(Default)]
pub struct Bus {
    subs: Vec<Sender<SuiteEvent>>,
}

impl Bus {
    /// An empty bus.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A receiver that gets later [`publish`](Self::publish) calls.
    pub fn subscribe(&mut self) -> Receiver<SuiteEvent> {
        let (tx, rx) = mpsc::channel();
        self.subs.push(tx);
        rx
    }

    /// Send `event` to every subscriber that is still listening.
    pub fn publish(&mut self, event: &SuiteEvent) {
        self.subs.retain(|tx| tx.send(event.clone()).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_peer_owns_the_radio() {
        let mut hub = RigHub::new();
        hub.claim(SuitePeer::FathomCw).unwrap();
        assert!(matches!(
            hub.claim(SuitePeer::FathomDigital),
            Err(IpcError::RadioBusy { .. })
        ));
        assert_eq!(
            hub.update(RigSnapshot {
                owner: SuitePeer::FathomLogger,
                freq_hz: 14_025_000,
                mode: "CW".into(),
                radio: "rig".into(),
                ..RigSnapshot::default()
            }),
            Err(IpcError::NotOwner)
        );
        hub.update(RigSnapshot {
            owner: SuitePeer::FathomCw,
            freq_hz: 14_025_000,
            mode: "CW".into(),
            radio: "rig".into(),
            split: true,
            tx_freq_hz: 14_026_000,
            ..RigSnapshot::default()
        })
        .unwrap();
        assert!(hub.last().unwrap().split);
        hub.queue_qsy(QsyRequest {
            freq_hz: 7_074_000,
            mode: Some("USB".into()),
            call: "K1AMXT".into(),
        });
        assert_eq!(hub.take_qsy().unwrap().call, "K1AMXT");
        hub.release(SuitePeer::FathomLogger);
        assert_eq!(hub.owner(), Some(SuitePeer::FathomCw));
        hub.release(SuitePeer::FathomCw);
        hub.claim(SuitePeer::FathomModem).unwrap();
    }

    #[test]
    fn a_subscriber_receives_a_logged_contact() {
        let mut bus = Bus::new();
        let rx = bus.subscribe();
        let event = SuiteEvent::QsoLogged {
            qso: QsoNotice {
                call: "K1AMXT".into(),
                freq_hz: 14_074_000,
                mode: "FT8".into(),
                grid: "FN31".into(),
                time_on: "20261217 194400".into(),
                rst_sent: "-06".into(),
                rst_rcvd: "+02".into(),
                adif: "<CALL:6>K1AMXT<EOR>".into(),
                event_id: "0123456789abcdef0123456789abcdef".into(),
                utc_ms: Some(1_766_000_640_000),
            },
        };
        bus.publish(&event);
        assert_eq!(rx.recv().unwrap(), event);
    }
}
