//! KISS framing, from "The KISS TNC: A simple Host-to-TNC communications
//! protocol" (Chepponis and Karn, 1987).
//!
//! A frame is `FEND`, a type byte, the data with `FEND` and `FESC`
//! transposed, and `FEND`. The type byte's high nibble is the TNC port and
//! its low nibble the command; command 0 is a data frame. A TNC sends the
//! AX.25 frame without its FCS.

/// Frame end.
pub const FEND: u8 = 0xC0;
/// Frame escape.
pub const FESC: u8 = 0xDB;
/// Transposed frame end, after `FESC`.
pub const TFEND: u8 = 0xDC;
/// Transposed frame escape, after `FESC`.
pub const TFESC: u8 = 0xDD;

/// Command nibble of a data frame.
pub const DATA: u8 = 0;

/// The longest frame kept, in unescaped bytes. Anything longer is dropped.
pub const MAX_FRAME: usize = 2048;

/// One frame from the TNC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KissFrame {
    pub port: u8,
    pub command: u8,
    pub data: Vec<u8>,
}

impl KissFrame {
    /// A received AX.25 frame, as opposed to a TNC parameter.
    #[must_use]
    pub fn is_data(&self) -> bool {
        self.command == DATA
    }
}

/// Splits a TNC's byte stream into frames. Bytes before the first `FEND`,
/// frames with a bad escape, and oversized frames are dropped, and
/// [`KissDecoder::dropped`] counts the last two.
#[derive(Debug, Default)]
pub struct KissDecoder {
    buf: Vec<u8>,
    synced: bool,
    escaped: bool,
    broken: bool,
    dropped: u64,
}

impl KissDecoder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Frames dropped for a bad escape or for length.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Feed bytes; returns every frame they complete.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<KissFrame> {
        let mut out = Vec::new();
        for &b in bytes {
            if b == FEND {
                if self.synced && !self.buf.is_empty() {
                    if self.broken || self.escaped {
                        self.dropped += 1;
                    } else {
                        out.push(KissFrame {
                            port: self.buf[0] >> 4,
                            command: self.buf[0] & 0x0F,
                            data: self.buf[1..].to_vec(),
                        });
                    }
                }
                self.synced = true;
                self.buf.clear();
                self.escaped = false;
                self.broken = false;
                continue;
            }
            if !self.synced || self.broken {
                continue;
            }
            let byte = if self.escaped {
                self.escaped = false;
                match b {
                    TFEND => FEND,
                    TFESC => FESC,
                    _ => {
                        self.broken = true;
                        continue;
                    }
                }
            } else if b == FESC {
                self.escaped = true;
                continue;
            } else {
                b
            };
            if self.buf.len() > MAX_FRAME {
                self.broken = true;
                continue;
            }
            self.buf.push(byte);
        }
        out
    }
}

/// Frame `data` for `port` and `command`. Used to build fixtures; the
/// receive path never sends to a TNC.
#[must_use]
pub fn encode(port: u8, command: u8, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 4);
    out.push(FEND);
    out.push((port << 4) | (command & 0x0F));
    for &b in data {
        match b {
            FEND => out.extend([FESC, TFEND]),
            FESC => out.extend([FESC, TFESC]),
            _ => out.push(b),
        }
    }
    out.push(FEND);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_round_trip_and_split_reads_reassemble() {
        let data = [1, FEND, 2, FESC, 3, TFEND, TFESC];
        let wire = encode(2, DATA, &data);
        assert_eq!(&wire[..4], &[FEND, 0x20, 1, FESC]);
        let mut decoder = KissDecoder::new();
        let mut frames = Vec::new();
        for chunk in wire.chunks(3) {
            frames.extend(decoder.push(chunk));
        }
        assert_eq!(
            frames,
            vec![KissFrame {
                port: 2,
                command: DATA,
                data: data.to_vec()
            }]
        );
    }

    #[test]
    fn noise_empty_frames_bad_escapes_and_oversize_are_dropped() {
        let mut wire = vec![0x41, 0x42]; // before the first FEND
        wire.extend([FEND, FEND, FEND]); // empty frames
        wire.extend([0x00, 0x01, FESC, 0x99, 0x02, FEND]); // bad escape
        wire.extend([0x00, 0x01, FESC, FEND]); // escape cut short
        wire.push(0x00);
        wire.extend(std::iter::repeat(0x55).take(MAX_FRAME + 10));
        wire.push(FEND);
        wire.extend(encode(0, DATA, b"ok"));
        let mut decoder = KissDecoder::new();
        let frames = decoder.push(&wire);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].data, b"ok");
        assert_eq!(decoder.dropped(), 3);
    }

    #[test]
    fn a_parameter_frame_is_not_data() {
        let frames = KissDecoder::new().push(&encode(0, 1, &[50]));
        assert!(!frames[0].is_data());
    }
}
