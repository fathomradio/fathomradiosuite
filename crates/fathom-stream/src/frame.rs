// SPDX-License-Identifier: GPL-2.0-or-later

//! Blocks and their bytes on the wire.
//!
//! A frame is a little-endian `u32` length, a kind byte and the body. The
//! length counts the kind byte and the body.

use std::io::{self, Read};

use crate::negotiate::Payload;

/// Most values in one block: 65,536 I/Q samples, or 131,072 of audio.
pub const MAX_BLOCK_VALUES: usize = 131_072;

/// Fixed part of a block's body.
const BLOCK_HEADER: usize = 8 + 8 + 8 + 8 + 4 + 4 + 1;

/// Longest frame, counted as the length field counts it.
pub const MAX_FRAME_BYTES: usize = 1 + BLOCK_HEADER + 4 * MAX_BLOCK_VALUES;

const KIND_BLOCK: u8 = 1;
const KIND_GAP: u8 = 2;
const KIND_END: u8 = 3;

const FLAG_DISCONTINUITY: u8 = 1;

/// A run of samples from one tuning.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// Changes on every retune or restart of the source, and never goes back.
    pub epoch: u64,
    /// Index of the first sample, counted from the start of the source.
    pub start_sample: u64,
    /// RF at the centre of I/Q, or the receiver's dial for audio, in Hz.
    pub center_hz: Option<f64>,
    /// UTC of the first sample, in ns since 1970, when the source is timed.
    pub utc_ns: Option<i64>,
    /// Receiver gain in dB, when known.
    pub gain_db: Option<f32>,
    /// Samples at full scale.
    pub clipped: u32,
    /// The block does not continue the previous one.
    pub discontinuity: bool,
    pub payload: Payload,
    /// Full scale is ±1. I/Q is interleaved, I first.
    pub values: Vec<f32>,
}

impl Block {
    /// Samples held: pairs for I/Q.
    #[must_use]
    pub fn samples(&self) -> usize {
        self.values.len() / self.payload.width()
    }
}

/// What a client receives next.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Block(Block),
    /// This client fell behind and these blocks were dropped for it.
    Gap {
        blocks: u64,
        samples: u64,
    },
    /// The source ended. Nothing follows.
    Ended(String),
}

/// Why bytes could not be read as a frame.
#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    /// Longer than [`MAX_FRAME_BYTES`], or empty.
    Length(usize),
    Kind(u8),
    /// The body does not match its kind.
    Body(&'static str),
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Length(n) => write!(f, "frame length {n} is outside 1..={MAX_FRAME_BYTES}"),
            Self::Kind(kind) => write!(f, "unknown frame kind {kind}"),
            Self::Body(why) => write!(f, "malformed frame: {why}"),
        }
    }
}

impl std::error::Error for FrameError {}

impl From<io::Error> for FrameError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// `event` as bytes. A block over [`MAX_BLOCK_VALUES`], or one whose values
/// are not whole samples, is refused.
pub(crate) fn encode(event: &Event) -> Result<Vec<u8>, FrameError> {
    let mut out = vec![0; 4];
    match event {
        Event::Block(block) => {
            if block.values.len() > MAX_BLOCK_VALUES {
                return Err(FrameError::Body("too many values"));
            }
            if !block.values.len().is_multiple_of(block.payload.width()) {
                return Err(FrameError::Body("half a sample"));
            }
            out.reserve(1 + BLOCK_HEADER + 4 * block.values.len());
            out.push(KIND_BLOCK);
            out.extend_from_slice(&block.epoch.to_le_bytes());
            out.extend_from_slice(&block.start_sample.to_le_bytes());
            out.extend_from_slice(&block.center_hz.unwrap_or(f64::NAN).to_le_bytes());
            out.extend_from_slice(&block.utc_ns.unwrap_or(i64::MIN).to_le_bytes());
            out.extend_from_slice(&block.gain_db.unwrap_or(f32::NAN).to_le_bytes());
            out.extend_from_slice(&block.clipped.to_le_bytes());
            out.push(if block.discontinuity {
                FLAG_DISCONTINUITY
            } else {
                0
            });
            for value in &block.values {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        Event::Gap { blocks, samples } => {
            out.push(KIND_GAP);
            out.extend_from_slice(&blocks.to_le_bytes());
            out.extend_from_slice(&samples.to_le_bytes());
        }
        Event::Ended(reason) => {
            out.push(KIND_END);
            let reason: String = reason.chars().take(200).collect();
            out.extend_from_slice(reason.as_bytes());
        }
    }
    let length = (out.len() - 4) as u32;
    out[..4].copy_from_slice(&length.to_le_bytes());
    Ok(out)
}

/// Read one frame. `Ok(None)` is a clean end between frames.
pub(crate) fn read(from: &mut impl Read, payload: Payload) -> Result<Option<Event>, FrameError> {
    let mut length = [0; 4];
    let mut have = 0;
    while have < length.len() {
        match from.read(&mut length[have..]) {
            Ok(0) if have == 0 => return Ok(None),
            Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
            Ok(n) => have += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err.into()),
        }
    }
    let length = u32::from_le_bytes(length) as usize;
    if !(1..=MAX_FRAME_BYTES).contains(&length) {
        return Err(FrameError::Length(length));
    }
    let mut frame = vec![0; length];
    from.read_exact(&mut frame)?;
    decode(frame[0], &frame[1..], payload).map(Some)
}

fn decode(kind: u8, body: &[u8], payload: Payload) -> Result<Event, FrameError> {
    let u64_at = |at: usize| u64::from_le_bytes(body[at..at + 8].try_into().expect("8 bytes"));
    let u32_at = |at: usize| u32::from_le_bytes(body[at..at + 4].try_into().expect("4 bytes"));
    match kind {
        KIND_BLOCK => {
            if body.len() < BLOCK_HEADER {
                return Err(FrameError::Body("short block"));
            }
            let samples = &body[BLOCK_HEADER..];
            if !samples.len().is_multiple_of(4 * payload.width()) {
                return Err(FrameError::Body("half a sample"));
            }
            let center = f64::from_bits(u64_at(16));
            let utc = u64_at(24) as i64;
            let gain = f32::from_bits(u32_at(32));
            Ok(Event::Block(Block {
                epoch: u64_at(0),
                start_sample: u64_at(8),
                center_hz: center.is_finite().then_some(center),
                utc_ns: (utc != i64::MIN).then_some(utc),
                gain_db: gain.is_finite().then_some(gain),
                clipped: u32_at(36),
                discontinuity: body[40] & FLAG_DISCONTINUITY != 0,
                payload,
                values: samples
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| {
                        let value = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                        if value.is_finite() {
                            value
                        } else {
                            0.0
                        }
                    })
                    .collect(),
            }))
        }
        KIND_GAP if body.len() == 16 => Ok(Event::Gap {
            blocks: u64_at(0),
            samples: u64_at(8),
        }),
        KIND_GAP => Err(FrameError::Body("gap length")),
        KIND_END => Ok(Event::Ended(String::from_utf8_lossy(body).into_owned())),
        other => Err(FrameError::Kind(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(payload: Payload) -> Block {
        Block {
            epoch: 3,
            start_sample: 1 << 40,
            center_hz: Some(7_030_000.5),
            utc_ns: Some(1_780_000_000_123_456_789),
            gain_db: Some(-12.5),
            clipped: 7,
            discontinuity: true,
            payload,
            values: vec![0.5, -0.25, 1.0, -1.0],
        }
    }

    #[test]
    fn every_event_survives_the_wire() {
        let bare = Block {
            center_hz: None,
            utc_ns: None,
            gain_db: None,
            discontinuity: false,
            values: Vec::new(),
            ..block(Payload::Audio)
        };
        for (payload, event) in [
            (Payload::Iq, Event::Block(block(Payload::Iq))),
            (Payload::Audio, Event::Block(block(Payload::Audio))),
            (Payload::Audio, Event::Block(bare)),
            (
                Payload::Iq,
                Event::Gap {
                    blocks: 2,
                    samples: 9_000,
                },
            ),
            (Payload::Iq, Event::Ended("recording ended".into())),
        ] {
            let bytes = encode(&event).unwrap();
            let mut from = bytes.as_slice();
            assert_eq!(read(&mut from, payload).unwrap(), Some(event));
            assert!(from.is_empty());
            assert!(read(&mut from, payload).unwrap().is_none());
        }
    }

    /// The layout `docs/receive-streams.md` gives, byte for byte.
    #[test]
    fn the_block_layout_is_fixed() {
        let bytes = encode(&Event::Block(Block {
            epoch: 1,
            start_sample: 2,
            center_hz: Some(1.0),
            utc_ns: Some(3),
            gain_db: Some(1.0),
            clipped: 4,
            discontinuity: true,
            payload: Payload::Audio,
            values: vec![1.0],
        }))
        .unwrap();
        #[rustfmt::skip]
        let want = [
            46, 0, 0, 0, 1,
            1, 0, 0, 0, 0, 0, 0, 0,
            2, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0xf0, 0x3f,
            3, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0x80, 0x3f,
            4, 0, 0, 0,
            1,
            0, 0, 0x80, 0x3f,
        ];
        assert_eq!(bytes, want);
    }

    #[test]
    fn malformed_frames_are_errors() {
        let read = |bytes: &[u8]| read(&mut &bytes[..], Payload::Iq);
        assert!(matches!(read(&[0; 4]), Err(FrameError::Length(0))));
        assert!(matches!(read(&[0xff; 4]), Err(FrameError::Length(_))));
        assert!(matches!(read(&[1, 0]), Err(FrameError::Io(_))));
        assert!(matches!(read(&[9, 0, 0, 0, 1]), Err(FrameError::Io(_))));
        assert!(matches!(read(&[1, 0, 0, 0, 9]), Err(FrameError::Kind(9))));
        assert!(matches!(read(&[1, 0, 0, 0, 1]), Err(FrameError::Body(_))));
        assert!(matches!(read(&[1, 0, 0, 0, 2]), Err(FrameError::Body(_))));
        // One value is half an I/Q sample.
        let half = encode(&Event::Block(Block {
            payload: Payload::Audio,
            values: vec![0.0],
            ..block(Payload::Audio)
        }))
        .unwrap();
        assert!(matches!(read(&half), Err(FrameError::Body(_))));
    }

    #[test]
    fn samples_that_are_not_numbers_read_as_silence() {
        let bytes = encode(&Event::Block(Block {
            values: vec![f32::NAN, f32::INFINITY, 0.5, -0.5],
            ..block(Payload::Iq)
        }))
        .unwrap();
        let Some(Event::Block(got)) = read(&mut bytes.as_slice(), Payload::Iq).unwrap() else {
            panic!("a block");
        };
        assert_eq!(got.values, [0.0, 0.0, 0.5, -0.5]);
    }

    #[test]
    fn an_oversized_block_is_not_sent() {
        let big = Block {
            values: vec![0.0; MAX_BLOCK_VALUES + 2],
            ..block(Payload::Iq)
        };
        assert!(encode(&Event::Block(big)).is_err());
        let odd = Block {
            values: vec![0.0; 3],
            ..block(Payload::Iq)
        };
        assert!(encode(&Event::Block(odd)).is_err());
    }
}
