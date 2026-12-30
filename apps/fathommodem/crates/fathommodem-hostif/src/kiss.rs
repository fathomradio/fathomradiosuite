// SPDX-License-Identifier: GPL-2.0-or-later

//! KISS framing.
//!
//! A KISS frame on the byte stream is `FEND`, a command byte, the
//! payload with `FEND` and `FESC` escaped, and `FEND`. The command
//! byte's high nibble is the port and its low nibble the command;
//! command 0 carries data. The other commands set radio timing
//! parameters, which the modem handles itself, so they are read and
//! passed on for the caller to ignore.

/// Frame delimiter.
pub const FEND: u8 = 0xC0;
/// Escape.
pub const FESC: u8 = 0xDB;
/// Escaped `FEND`.
pub const TFEND: u8 = 0xDC;
/// Escaped `FESC`.
pub const TFESC: u8 = 0xDD;

/// Command nibble of a data frame.
pub const DATA: u8 = 0;

/// Largest payload a [`Decoder`] collects; longer frames are dropped.
pub const MAX_FRAME: usize = 64 * 1024;

/// One KISS frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Port, 0 to 15.
    pub port: u8,
    /// Command, 0 to 15; [`DATA`] for data.
    pub command: u8,
    /// The payload, unescaped.
    pub payload: Vec<u8>,
}

impl Frame {
    /// A data frame on port 0.
    #[must_use]
    pub fn data(payload: Vec<u8>) -> Self {
        Self {
            port: 0,
            command: DATA,
            payload,
        }
    }

    /// Append the frame, escaped and delimited, to `out`.
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.push(FEND);
        out.push((self.port << 4) | (self.command & 15));
        for &b in &self.payload {
            match b {
                FEND => out.extend_from_slice(&[FESC, TFEND]),
                FESC => out.extend_from_slice(&[FESC, TFESC]),
                b => out.push(b),
            }
        }
        out.push(FEND);
    }
}

/// Finds frames in a byte stream that may arrive in pieces.
#[derive(Clone, Debug, Default)]
pub struct Decoder {
    buffer: Vec<u8>,
    in_frame: bool,
    escape: bool,
    overflow: bool,
}

impl Decoder {
    /// A decoder waiting for the first `FEND`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Take in `bytes` and append every frame they complete to `out`.
    /// Bytes before the first `FEND` are ignored, as are empty frames,
    /// frames over [`MAX_FRAME`] and bad escapes.
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<Frame>) {
        for &b in bytes {
            if b == FEND {
                if self.in_frame && !self.overflow && !self.buffer.is_empty() {
                    let command = self.buffer[0];
                    out.push(Frame {
                        port: command >> 4,
                        command: command & 15,
                        payload: self.buffer[1..].to_vec(),
                    });
                }
                self.buffer.clear();
                self.in_frame = true;
                self.escape = false;
                self.overflow = false;
                continue;
            }
            if !self.in_frame || self.overflow {
                continue;
            }
            let byte = if self.escape {
                self.escape = false;
                match b {
                    TFEND => FEND,
                    TFESC => FESC,
                    // A bad escape spoils the frame.
                    _ => {
                        self.overflow = true;
                        continue;
                    }
                }
            } else if b == FESC {
                self.escape = true;
                continue;
            } else {
                b
            };
            if self.buffer.len() > MAX_FRAME {
                self.overflow = true;
                continue;
            }
            self.buffer.push(byte);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Decoder, Frame, FEND, FESC, TFEND, TFESC};

    #[test]
    fn escapes_and_unescapes() {
        let frame = Frame::data(vec![1, FEND, 2, FESC, 3]);
        let mut wire = Vec::new();
        frame.encode(&mut wire);
        assert_eq!(wire, [FEND, 0, 1, FESC, TFEND, 2, FESC, TFESC, 3, FEND]);
        let mut out = Vec::new();
        Decoder::new().push(&wire, &mut out);
        assert_eq!(out, [frame]);
    }

    #[test]
    fn frames_arrive_in_pieces() {
        let mut wire = vec![0x55, 0x66];
        let a = Frame::data(b"first".to_vec());
        let b = Frame {
            port: 3,
            command: 1,
            payload: vec![40],
        };
        a.encode(&mut wire);
        wire.push(FEND);
        b.encode(&mut wire);
        let mut decoder = Decoder::new();
        let mut out = Vec::new();
        for byte in &wire {
            decoder.push(std::slice::from_ref(byte), &mut out);
        }
        assert_eq!(out, [a, b]);
    }

    #[test]
    fn drops_bad_frames() {
        let mut out = Vec::new();
        let mut decoder = Decoder::new();
        decoder.push(&[FEND, 0, 1, FESC, 7, 2, FEND], &mut out);
        let mut long = vec![FEND, 0];
        long.resize(super::MAX_FRAME + 10, 9);
        long.push(FEND);
        decoder.push(&long, &mut out);
        assert!(out.is_empty());
        decoder.push(&[0, 5, FEND], &mut out);
        assert_eq!(out, [Frame::data(vec![5])]);
    }
}
