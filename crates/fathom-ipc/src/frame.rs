// SPDX-License-Identifier: GPL-2.0-or-later

//! Length-prefixed frames for [`SuiteEvent`](crate::SuiteEvent).
//!
//! A frame is `FIPC`, a version byte, a flags byte, a big-endian payload
//! length, and the JSON object. Flags are zero. A reader that sees a short
//! buffer waits. A bad magic, a bad version, or a length above
//! [`MAX_FRAME`](crate::MAX_FRAME) is an error.

use crate::{IpcError, SuiteEvent, MAX_FRAME};

/// Bytes before the JSON payload.
pub const FRAME_HEADER: usize = 10;

const MAGIC: &[u8; 4] = b"FIPC";
const VERSION: u8 = 1;

/// Write `event` as one frame.
///
/// # Errors
///
/// The JSON encoding failed, or the payload is larger than [`MAX_FRAME`](crate::MAX_FRAME).
pub fn encode_frame(event: &SuiteEvent) -> Result<Vec<u8>, IpcError> {
    let payload = serde_json::to_vec(event).map_err(|err| IpcError::Json(err.to_string()))?;
    if payload.len() > MAX_FRAME {
        return Err(IpcError::TooLarge(payload.len()));
    }
    let mut out = Vec::with_capacity(FRAME_HEADER + payload.len());
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.push(0);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Take one frame from the front of `bytes`.
///
/// `Ok(None)` means the buffer does not hold a whole frame yet.
///
/// # Errors
///
/// The magic, version, length, or JSON is not a frame this crate accepts.
pub fn decode_frame(bytes: &[u8]) -> Result<Option<(SuiteEvent, usize)>, IpcError> {
    if bytes.len() < FRAME_HEADER {
        return Ok(None);
    }
    if &bytes[0..4] != MAGIC {
        return Err(IpcError::BadMagic);
    }
    if bytes[4] != VERSION {
        return Err(IpcError::Version(bytes[4]));
    }
    let len = u32::from_be_bytes(bytes[6..10].try_into().expect("four bytes")) as usize;
    if len > MAX_FRAME {
        return Err(IpcError::TooLarge(len));
    }
    let total = FRAME_HEADER + len;
    if bytes.len() < total {
        return Ok(None);
    }
    let event = serde_json::from_slice(&bytes[FRAME_HEADER..total])
        .map_err(|err| IpcError::Json(err.to_string()))?;
    Ok(Some((event, total)))
}

/// Bytes that are not yet a finished frame.
#[derive(Debug, Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

impl Decoder {
    /// An empty decoder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Append `chunk` and return every finished event.
    ///
    /// # Errors
    ///
    /// A finished frame was not valid. The decoder has consumed that frame.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SuiteEvent>, IpcError> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        loop {
            match decode_frame(&self.buf)? {
                None => return Ok(out),
                Some((event, n)) => {
                    self.buf.drain(..n);
                    // An event from a later API is skipped, not an error.
                    if event != SuiteEvent::Unknown {
                        out.push(event);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReleaseReason, RigSnapshot, SuiteEvent, SuitePeer};

    fn hello() -> SuiteEvent {
        SuiteEvent::Hello {
            peer: SuitePeer::FathomCw,
            version: "0.1.0".into(),
            client: "cw-1".into(),
            api: Some(crate::ApiVersion::CURRENT),
        }
    }

    #[test]
    fn a_frame_round_trips_and_a_partial_header_waits() {
        let bytes = encode_frame(&hello()).unwrap();
        let mut decoder = Decoder::new();
        assert!(decoder.push(&bytes[..4]).unwrap().is_empty());
        let got = decoder.push(&bytes[4..]).unwrap();
        assert_eq!(got, vec![hello()]);
    }

    #[test]
    fn two_frames_in_one_chunk_stay_in_order() {
        let mut bytes = encode_frame(&hello()).unwrap();
        bytes.extend(
            encode_frame(&SuiteEvent::PttReleased {
                client: "cw-1".into(),
                lease: 7,
                reason: ReleaseReason::Timeout,
            })
            .unwrap(),
        );
        let got = Decoder::new().push(&bytes).unwrap();
        assert_eq!(got.len(), 2);
        assert!(matches!(got[0], SuiteEvent::Hello { .. }));
        assert!(matches!(
            got[1],
            SuiteEvent::PttReleased {
                lease: 7,
                reason: ReleaseReason::Timeout,
                ..
            }
        ));
    }

    fn raw_frame(json: &str) -> Vec<u8> {
        let mut bytes = Vec::from(&b"FIPC"[..]);
        bytes.push(1);
        bytes.push(0);
        bytes.extend_from_slice(&(json.len() as u32).to_be_bytes());
        bytes.extend_from_slice(json.as_bytes());
        bytes
    }

    #[test]
    fn an_event_from_a_later_api_is_skipped() {
        let mut bytes = raw_frame(r#"{"type":"from_the_future","x":1}"#);
        bytes.extend(encode_frame(&hello()).unwrap());
        let got = Decoder::new().push(&bytes).unwrap();
        assert_eq!(got, vec![hello()]);
    }

    #[test]
    fn a_hello_and_welcome_without_a_version_still_parse() {
        let bytes =
            raw_frame(r#"{"type":"hello","peer":"fathom_cw","version":"0.1.0","client":"cw-1"}"#);
        let got = Decoder::new().push(&bytes).unwrap();
        assert!(matches!(got[0], SuiteEvent::Hello { api: None, .. }));
        let bytes = raw_frame(r#"{"type":"welcome","version":"0.1.0"}"#);
        let got = Decoder::new().push(&bytes).unwrap();
        assert!(matches!(got[0], SuiteEvent::Welcome { api: None, .. }));
        // An old peer reads a new hello: the extra field is ignored by serde.
        let json = serde_json::to_string(&hello()).unwrap();
        let want = format!(
            r#""api":{{"major":{},"minor":{}}}"#,
            crate::ApiVersion::CURRENT.major,
            crate::ApiVersion::CURRENT.minor
        );
        assert!(json.contains(&want), "{json}");
    }

    #[test]
    fn a_bad_magic_a_new_version_and_a_huge_length_fail() {
        let mut bytes = encode_frame(&hello()).unwrap();
        bytes[0] = b'X';
        assert_eq!(decode_frame(&bytes).unwrap_err(), IpcError::BadMagic);
        bytes[0] = b'F';
        bytes[4] = 9;
        assert_eq!(decode_frame(&bytes).unwrap_err(), IpcError::Version(9));
        let mut huge = Vec::from(&b"FIPC"[..]);
        huge.push(1);
        huge.push(0);
        huge.extend_from_slice(&((MAX_FRAME as u32) + 1).to_be_bytes());
        assert!(matches!(
            decode_frame(&huge).unwrap_err(),
            IpcError::TooLarge(_)
        ));
    }

    #[test]
    fn every_event_survives_json_inside_a_frame() {
        let snapshot = RigSnapshot {
            owner: SuitePeer::Station,
            freq_hz: 14_025_000,
            mode: "CW".into(),
            radio: "rigctld".into(),
            split: true,
            tx_freq_hz: 14_026_000,
            passband_hz: 500,
            cw_pitch_hz: Some(600),
        };
        let events = vec![
            hello(),
            SuiteEvent::Welcome {
                version: "0.1.0".into(),
                api: Some(crate::ApiVersion::CURRENT),
            },
            SuiteEvent::CatHealth {
                health: crate::CatHealth::default(),
            },
            SuiteEvent::DiagnosticsRequest {
                client: "cw-1".into(),
            },
            SuiteEvent::Bye {
                client: "cw-1".into(),
            },
            SuiteEvent::RigState {
                snapshot: snapshot.clone(),
            },
            SuiteEvent::Claim {
                peer: SuitePeer::FathomDigital,
                client: "dig".into(),
            },
            SuiteEvent::ClaimDenied {
                owner: SuitePeer::Station,
                peer: SuitePeer::FathomDigital,
            },
            SuiteEvent::Release {
                peer: SuitePeer::Station,
                client: "station".into(),
            },
            SuiteEvent::Qsy {
                freq_hz: 7_074_000,
                mode: Some("USB".into()),
                call: "K1AMXT".into(),
            },
            SuiteEvent::SetDial {
                freq_hz: 7_074_000,
                mode: None,
                passband_hz: None,
            },
            SuiteEvent::SetSplit {
                enabled: true,
                tx_freq_hz: Some(7_076_000),
            },
            SuiteEvent::Dial {
                freq_hz: 10_138_700,
                mode: "FT8".into(),
                passband_hz: 0,
                split: false,
                tx_freq_hz: 0,
                source: SuitePeer::WsjtX,
            },
            SuiteEvent::PttRequest {
                client: "cw-1".into(),
                hold_ms: 1_000,
            },
            SuiteEvent::PttGrant {
                client: "cw-1".into(),
                lease: 1,
                hold_ms: 1_000,
            },
            SuiteEvent::PttDeny {
                client: "mod".into(),
                holder: "cw-1".into(),
            },
            SuiteEvent::PttKey {
                client: "cw-1".into(),
                lease: 1,
            },
            SuiteEvent::PttUnkey {
                client: "cw-1".into(),
                lease: 1,
            },
            SuiteEvent::PttRelease {
                client: "cw-1".into(),
                lease: 1,
            },
            SuiteEvent::PttReleased {
                client: "cw-1".into(),
                lease: 1,
                reason: ReleaseReason::Client,
            },
            SuiteEvent::PttState {
                client: "cw-1".into(),
                lease: 1,
                keyed: true,
            },
            SuiteEvent::Spot {
                spot: crate::SpotNotice {
                    call: "K1AMXT".into(),
                    freq_hz: 14_025_000,
                    mode: "CW".into(),
                    snr: 12,
                    grid: "FN31".into(),
                    comment: "cq".into(),
                    peer: SuitePeer::FathomCw,
                    event_id: "0123456789abcdef0123456789abcdef".into(),
                    utc_ms: Some(1_766_000_640_000),
                },
            },
            SuiteEvent::QsoLogged {
                qso: crate::QsoNotice {
                    call: "K1AMXT".into(),
                    freq_hz: 14_025_000,
                    mode: "CW".into(),
                    grid: "FN31".into(),
                    time_on: "20261217 194400".into(),
                    rst_sent: "599".into(),
                    rst_rcvd: "599".into(),
                    adif: "<CALL:6>K1AMXT<EOR>".into(),
                    event_id: String::new(),
                    utc_ms: None,
                },
            },
            SuiteEvent::Audio {
                audio: crate::AudioMeta {
                    device: "default".into(),
                    direction: crate::AudioDirection::Capture,
                    sample_rate_hz: 48_000,
                    channels: 1,
                    sample_format: "f32".into(),
                },
            },
            SuiteEvent::ClearDecodes { window: 0 },
            SuiteEvent::Fault {
                text: "passive receive".into(),
            },
        ];
        for event in events {
            let back = Decoder::new().push(&encode_frame(&event).unwrap()).unwrap();
            assert_eq!(back, vec![event]);
        }
    }
}
