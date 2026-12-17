use std::sync::mpsc::{self, Receiver, Sender};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use fathomlogger_core::Qso;

/// A program on the local suite bus. One of them owns the radio's serial port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuitePeer {
    FathomCw,
    FathomDigital,
    FathomModem,
    FathomLogger,
    WsjtX,
}

impl SuitePeer {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FathomCw => "fathomcw",
            Self::FathomDigital => "fathomdigital",
            Self::FathomModem => "fathommodem",
            Self::FathomLogger => "fathomlogger",
            Self::WsjtX => "wsjt-x",
        }
    }
}

/// JSON events the desktop shell will carry on `ws://127.0.0.1` between suite apps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SuiteEvent {
    Hello {
        peer: SuitePeer,
        version: String,
    },
    RigState {
        owner: SuitePeer,
        freq_hz: u64,
        mode: String,
        radio: String,
    },
    Qsy {
        freq_hz: u64,
        mode: Option<String>,
        call: String,
    },
    QsoLogged {
        qso: Box<Qso>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RigSnapshot {
    pub owner: SuitePeer,
    pub freq_hz: u64,
    pub mode: String,
    pub radio: String,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum IpcError {
    #[error("{peer} cannot claim the radio; {owner} already owns it")]
    RadioBusy { owner: String, peer: String },
    #[error("only the radio owner can publish rig state")]
    NotOwner,
}

/// Which suite app currently has the COM port.
#[derive(Debug, Default)]
pub struct RigHub {
    owner: Option<SuitePeer>,
    last: Option<RigSnapshot>,
}

impl RigHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn owner(&self) -> Option<SuitePeer> {
        self.owner
    }

    pub fn last(&self) -> Option<&RigSnapshot> {
        self.last.as_ref()
    }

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

    pub fn release(&mut self, peer: SuitePeer) {
        if self.owner == Some(peer) {
            self.owner = None;
        }
    }

    pub fn update(&mut self, snapshot: RigSnapshot) -> Result<(), IpcError> {
        if self.owner != Some(snapshot.owner) {
            return Err(IpcError::NotOwner);
        }
        self.last = Some(snapshot);
        Ok(())
    }
}

/// In-process stand-in for the WebSocket bus. Subscribers receive cloned events.
#[derive(Default)]
pub struct LocalBus {
    subs: Vec<Sender<SuiteEvent>>,
}

impl LocalBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&mut self) -> Receiver<SuiteEvent> {
        let (tx, rx) = mpsc::channel();
        self.subs.push(tx);
        rx
    }

    pub fn publish(&mut self, event: &SuiteEvent) {
        self.subs.retain(|tx| tx.send(event.clone()).is_ok());
    }
}

pub fn to_json(event: &SuiteEvent) -> Result<String, serde_json::Error> {
    serde_json::to_string(event)
}

pub fn from_json(text: &str) -> Result<SuiteEvent, serde_json::Error> {
    serde_json::from_str(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{Callsign, UtcDate, UtcTime};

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
            }),
            Err(IpcError::NotOwner)
        );
        hub.update(RigSnapshot {
            owner: SuitePeer::FathomCw,
            freq_hz: 14_025_000,
            mode: "CW".into(),
            radio: "rig".into(),
        })
        .unwrap();
        hub.release(SuitePeer::FathomCw);
        hub.claim(SuitePeer::FathomModem).unwrap();
    }

    #[test]
    fn a_logged_qso_reaches_a_subscriber() {
        let mut bus = LocalBus::new();
        let rx = bus.subscribe();
        let qso = Qso::new(
            Callsign::parse("N0CALL").unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        let event = SuiteEvent::QsoLogged {
            qso: Box::new(qso.clone()),
        };
        bus.publish(&event);
        let got = rx.recv().unwrap();
        let json = to_json(&got).unwrap();
        let back = from_json(&json).unwrap();
        assert_eq!(back, SuiteEvent::QsoLogged { qso: Box::new(qso) });
    }
}
