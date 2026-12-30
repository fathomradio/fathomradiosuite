// SPDX-License-Identifier: GPL-2.0-or-later

//! Link messages: what one codeword carries.
//!
//! Every codeword carries one message in its information bytes. The
//! first byte is the message kind, the last two a CRC-16 (see the CRC
//! module) of everything before them, most significant byte first.
//! Unused bytes between are zero. Multi-byte numbers are big-endian.
//! Nothing is encrypted or compressed; callsigns are ASCII.
//!
//! | kind | message           | fields after the kind byte                          |
//! |------|-------------------|-----------------------------------------------------|
//! | 0    | fill              | none, and no CRC: the all-zero codeword             |
//! | 1    | connect request   | session, from call, to call, top mode               |
//! | 2    | connect accept    | session, from call, to call, first mode             |
//! | 3    | data              | session, flags, offset (4), length, bytes           |
//! | 4    | acknowledgement   | session, burst, decoded map (8), prefix (4), mode, SNR, flags |
//! | 5    | disconnect        | session, from call, to call                          |
//! | 6    | disconnect accept | session, from call, to call                          |
//! | 7    | identification    | from call                                           |
//! | 8    | turn              | session, mode, flags                                |
//! | 9    | break             | session, flags                                      |
//!
//! Version 4 adds, for sessions that can be resumed:
//!
//! | kind | message           | fields after the kind byte                          |
//! |------|-------------------|-----------------------------------------------------|
//! | 10   | resumable connect | session, from call, to call, top mode, token (8)    |
//! | 11   | resume request    | session, from call, to call, top mode, token (8), received (4), CRC-32 (4) |
//! | 12   | resume accept     | session, from call, to call, first mode, received (4), CRC-32 (4) |
//! | 13   | resume refusal    | session, from call, to call                          |
//!
//! `received` counts the bytes of the other station's stream that have
//! arrived and been passed on, and the CRC-32 is over those bytes.
//!
//! Each station's data is one byte stream for the whole session, and a
//! data message's offset counts from the start of the sending station's
//! stream. A data message's flags are zero. An acknowledgement's flags
//! have bit 0 set when the acknowledging station wants the channel, to
//! send data of its own or to end the session, and bit 1 set when it
//! has data waiting. Its SNR is in half-decibel steps, signed.
//!
//! A turn message hands the channel to the other station and names the
//! mode of its first data burst; bit 0 of its flags is set when the
//! station handing over still has data waiting, and so wants the channel
//! back. A break message asks the station that holds an idle channel to
//! hand it over; bit 0 of its flags is set when the asking station has
//! data waiting, and clear when it only wants to end the session.

use alloc::vec::Vec;

use fathommodem_phy::{SESSION_VERSION, VERSION};

use crate::callsign::Callsign;
use crate::crc::crc16;

/// Bytes of a data message that are not stream data: kind, session,
/// flags, offset, length and CRC.
pub const DATA_OVERHEAD: usize = 10;

const FILL: u8 = 0;
const CONNECT: u8 = 1;
const ACCEPT: u8 = 2;
const DATA: u8 = 3;
const ACK: u8 = 4;
const DISCONNECT: u8 = 5;
const DISCONNECT_ACCEPT: u8 = 6;
const IDENT: u8 = 7;
const TURN: u8 = 8;
const BREAK: u8 = 9;
const OPEN: u8 = 10;
const RESUME: u8 = 11;
const RESUME_ACCEPT: u8 = 12;
const RESUME_REFUSE: u8 = 13;

/// An acknowledgement of one data burst.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ack {
    /// Session number.
    pub session: u8,
    /// Burst number being acknowledged.
    pub burst: u8,
    /// Bit `i` is set when codeword `i` of the burst has been decoded.
    pub decoded: u64,
    /// Every byte before this offset has arrived.
    pub prefix: u32,
    /// Mode for the next burst.
    pub mode: u8,
    /// Mean SNR of the burst, in half-decibel steps.
    pub snr_half_db: i8,
    /// The acknowledging station wants the channel.
    pub wants_turn: bool,
    /// The acknowledging station has data waiting.
    pub has_data: bool,
}

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// Padding that fills out a frame.
    Fill,
    /// Asks a station for a session.
    Connect {
        /// Session number chosen by the caller.
        session: u8,
        /// Calling station.
        from: Callsign,
        /// Called station.
        to: Callsign,
        /// Fastest mode the caller will use.
        top_mode: u8,
    },
    /// Accepts a session.
    Accept {
        /// Session number.
        session: u8,
        /// Called station.
        from: Callsign,
        /// Calling station.
        to: Callsign,
        /// Mode of the first data burst.
        mode: u8,
    },
    /// Stream bytes.
    Data {
        /// Session number.
        session: u8,
        /// Offset of the first byte in the sending station's stream.
        offset: u32,
        /// The bytes.
        bytes: Vec<u8>,
    },
    /// Acknowledges a data burst.
    Ack(Ack),
    /// Ends a session.
    Disconnect {
        /// Session number.
        session: u8,
        /// Station ending the session.
        from: Callsign,
        /// The other station.
        to: Callsign,
    },
    /// Confirms the end of a session.
    DisconnectAccept {
        /// Session number.
        session: u8,
        /// Station confirming.
        from: Callsign,
        /// The other station.
        to: Callsign,
    },
    /// Station identification.
    Ident {
        /// The station.
        from: Callsign,
    },
    /// Hands the channel to the other station.
    Turn {
        /// Session number.
        session: u8,
        /// Mode of the other station's first data burst.
        mode: u8,
        /// The station handing over still has data waiting.
        more: bool,
    },
    /// Asks the station holding the channel to hand it over.
    Break {
        /// Session number.
        session: u8,
        /// The asking station has data waiting.
        has_data: bool,
    },
    /// Asks a station for a session that can be resumed. Version 4.
    Open {
        /// Session number chosen by the caller.
        session: u8,
        /// Calling station.
        from: Callsign,
        /// Called station.
        to: Callsign,
        /// Fastest mode the caller will use.
        top_mode: u8,
        /// Names the session if it breaks, never 0.
        token: u64,
    },
    /// Asks a station to go on with a broken session. Version 4.
    Resume {
        /// Session number chosen by the caller.
        session: u8,
        /// Calling station.
        from: Callsign,
        /// Called station.
        to: Callsign,
        /// Fastest mode the caller will use.
        top_mode: u8,
        /// The broken session's token.
        token: u64,
        /// What the caller has of the called station's stream.
        have: Have,
    },
    /// Goes on with a broken session. Version 4.
    ResumeAccept {
        /// Session number.
        session: u8,
        /// Called station.
        from: Callsign,
        /// Calling station.
        to: Callsign,
        /// Mode of the first data burst.
        mode: u8,
        /// What the called station has of the caller's stream.
        have: Have,
    },
    /// The session cannot go on. Version 4.
    ResumeRefuse {
        /// Session number.
        session: u8,
        /// Station refusing.
        from: Callsign,
        /// The other station.
        to: Callsign,
    },
}

/// How much of a stream a station has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Have {
    /// Bytes from the start of the stream.
    pub bytes: u32,
    /// CRC-32 of those bytes.
    pub crc: u32,
}

impl Message {
    /// Whether on-air `version` has this message. Version 4 opens a session
    /// with its own request in place of the connect request.
    #[must_use]
    pub fn in_version(&self, version: u8) -> bool {
        match self {
            Self::Connect { .. } => version == VERSION,
            Self::Open { .. }
            | Self::Resume { .. }
            | Self::ResumeAccept { .. }
            | Self::ResumeRefuse { .. } => version == SESSION_VERSION,
            _ => true,
        }
    }

    /// Write the message into `info`, a codeword's information bytes.
    /// Returns `false`, and writes nothing useful, if it does not fit.
    pub fn encode(&self, info: &mut [u8]) -> bool {
        info.fill(0);
        let n = info.len();
        if n < 3 {
            return false;
        }
        let mut w = Writer {
            buf: &mut info[..n - 2],
            pos: 0,
        };
        let ok = match self {
            Self::Fill => return true,
            Self::Connect {
                session,
                from,
                to,
                top_mode,
            } => {
                w.byte(CONNECT)
                    && w.byte(*session)
                    && w.call(from)
                    && w.call(to)
                    && w.byte(*top_mode)
            }
            Self::Accept {
                session,
                from,
                to,
                mode,
            } => w.byte(ACCEPT) && w.byte(*session) && w.call(from) && w.call(to) && w.byte(*mode),
            Self::Data {
                session,
                offset,
                bytes,
            } => {
                u8::try_from(bytes.len()).is_ok()
                    && w.byte(DATA)
                    && w.byte(*session)
                    && w.byte(0)
                    && w.bytes(&offset.to_be_bytes())
                    && w.byte(bytes.len() as u8)
                    && w.bytes(bytes)
            }
            Self::Ack(a) => {
                w.byte(ACK)
                    && w.byte(a.session)
                    && w.byte(a.burst)
                    && w.bytes(&a.decoded.to_be_bytes())
                    && w.bytes(&a.prefix.to_be_bytes())
                    && w.byte(a.mode)
                    && w.byte(a.snr_half_db as u8)
                    && w.byte(u8::from(a.wants_turn) | u8::from(a.has_data) << 1)
            }
            Self::Disconnect { session, from, to } => {
                w.byte(DISCONNECT) && w.byte(*session) && w.call(from) && w.call(to)
            }
            Self::DisconnectAccept { session, from, to } => {
                w.byte(DISCONNECT_ACCEPT) && w.byte(*session) && w.call(from) && w.call(to)
            }
            Self::Ident { from } => w.byte(IDENT) && w.call(from),
            Self::Turn {
                session,
                mode,
                more,
            } => w.byte(TURN) && w.byte(*session) && w.byte(*mode) && w.byte(u8::from(*more)),
            Self::Break { session, has_data } => {
                w.byte(BREAK) && w.byte(*session) && w.byte(u8::from(*has_data))
            }
            Self::Open {
                session,
                from,
                to,
                top_mode,
                token,
            } => {
                w.byte(OPEN)
                    && w.byte(*session)
                    && w.call(from)
                    && w.call(to)
                    && w.byte(*top_mode)
                    && w.bytes(&token.to_be_bytes())
            }
            Self::Resume {
                session,
                from,
                to,
                top_mode,
                token,
                have,
            } => {
                w.byte(RESUME)
                    && w.byte(*session)
                    && w.call(from)
                    && w.call(to)
                    && w.byte(*top_mode)
                    && w.bytes(&token.to_be_bytes())
                    && w.have(have)
            }
            Self::ResumeAccept {
                session,
                from,
                to,
                mode,
                have,
            } => {
                w.byte(RESUME_ACCEPT)
                    && w.byte(*session)
                    && w.call(from)
                    && w.call(to)
                    && w.byte(*mode)
                    && w.have(have)
            }
            Self::ResumeRefuse { session, from, to } => {
                w.byte(RESUME_REFUSE) && w.byte(*session) && w.call(from) && w.call(to)
            }
        };
        if !ok {
            info.fill(0);
            return false;
        }
        let crc = crc16(&info[..n - 2]);
        info[n - 2..].copy_from_slice(&crc.to_be_bytes());
        true
    }

    /// Read a message from a decoded codeword's information bytes.
    /// Returns `None` if the CRC fails or the message is malformed.
    #[must_use]
    pub fn decode(info: &[u8]) -> Option<Self> {
        let n = info.len();
        if n < 3 {
            return None;
        }
        if info.iter().all(|&b| b == 0) {
            return Some(Self::Fill);
        }
        let (body, crc) = info.split_at(n - 2);
        if crc16(body) != u16::from_be_bytes([crc[0], crc[1]]) {
            return None;
        }
        let mut r = Reader { buf: body, pos: 0 };
        let message = match r.byte()? {
            CONNECT => Self::Connect {
                session: r.byte()?,
                from: r.call()?,
                to: r.call()?,
                top_mode: r.byte()?,
            },
            ACCEPT => Self::Accept {
                session: r.byte()?,
                from: r.call()?,
                to: r.call()?,
                mode: r.byte()?,
            },
            DATA => {
                let session = r.byte()?;
                let _flags = r.byte()?;
                let offset = u32::from_be_bytes(r.array()?);
                let len = usize::from(r.byte()?);
                let bytes = r.take(len)?.to_vec();
                Self::Data {
                    session,
                    offset,
                    bytes,
                }
            }
            ACK => {
                let session = r.byte()?;
                let burst = r.byte()?;
                let decoded = u64::from_be_bytes(r.array()?);
                let prefix = u32::from_be_bytes(r.array()?);
                let mode = r.byte()?;
                let snr_half_db = r.byte()? as i8;
                let flags = r.byte()?;
                Self::Ack(Ack {
                    session,
                    burst,
                    decoded,
                    prefix,
                    mode,
                    snr_half_db,
                    wants_turn: flags & 1 != 0,
                    has_data: flags & 2 != 0,
                })
            }
            DISCONNECT => Self::Disconnect {
                session: r.byte()?,
                from: r.call()?,
                to: r.call()?,
            },
            DISCONNECT_ACCEPT => Self::DisconnectAccept {
                session: r.byte()?,
                from: r.call()?,
                to: r.call()?,
            },
            IDENT => Self::Ident { from: r.call()? },
            TURN => Self::Turn {
                session: r.byte()?,
                mode: r.byte()?,
                more: r.byte()? & 1 != 0,
            },
            BREAK => Self::Break {
                session: r.byte()?,
                has_data: r.byte()? & 1 != 0,
            },
            OPEN => Self::Open {
                session: r.byte()?,
                from: r.call()?,
                to: r.call()?,
                top_mode: r.byte()?,
                token: r.token()?,
            },
            RESUME => Self::Resume {
                session: r.byte()?,
                from: r.call()?,
                to: r.call()?,
                top_mode: r.byte()?,
                token: r.token()?,
                have: r.have()?,
            },
            RESUME_ACCEPT => Self::ResumeAccept {
                session: r.byte()?,
                from: r.call()?,
                to: r.call()?,
                mode: r.byte()?,
                have: r.have()?,
            },
            RESUME_REFUSE => Self::ResumeRefuse {
                session: r.byte()?,
                from: r.call()?,
                to: r.call()?,
            },
            FILL => return None,
            _ => return None,
        };
        // Everything after the message is zero.
        r.rest().iter().all(|&b| b == 0).then_some(message)
    }
}

struct Writer<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl Writer<'_> {
    fn bytes(&mut self, bytes: &[u8]) -> bool {
        let Some(dst) = self.buf.get_mut(self.pos..self.pos + bytes.len()) else {
            return false;
        };
        dst.copy_from_slice(bytes);
        self.pos += bytes.len();
        true
    }

    fn byte(&mut self, b: u8) -> bool {
        self.bytes(&[b])
    }

    fn call(&mut self, call: &Callsign) -> bool {
        self.bytes(&call.to_field())
    }

    fn have(&mut self, have: &Have) -> bool {
        self.bytes(&have.bytes.to_be_bytes()) && self.bytes(&have.crc.to_be_bytes())
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let out = self.buf.get(self.pos..self.pos + len)?;
        self.pos += len;
        Some(out)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn call(&mut self) -> Option<Callsign> {
        Callsign::from_field(self.take(Callsign::LEN)?)
    }

    fn token(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.array()?)).filter(|&t| t != 0)
    }

    fn have(&mut self) -> Option<Have> {
        Some(Have {
            bytes: u32::from_be_bytes(self.array()?),
            crc: u32::from_be_bytes(self.array()?),
        })
    }

    fn rest(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }
}

#[cfg(test)]
mod tests {
    use super::{Ack, Have, Message, DATA_OVERHEAD};
    use crate::callsign::Callsign;

    fn calls() -> (Callsign, Callsign) {
        (
            Callsign::new("N0CALL").unwrap(),
            Callsign::new("K1AMXT").unwrap(),
        )
    }

    /// `QTC 1 FN31` has arrived.
    const HAVE: Have = Have {
        bytes: 10,
        crc: 0x9D64_50C5,
    };

    fn all() -> Vec<Message> {
        let (a, b) = calls();
        vec![
            Message::Fill,
            Message::Connect {
                session: 7,
                from: a,
                to: b,
                top_mode: 9,
            },
            Message::Accept {
                session: 7,
                from: b,
                to: a,
                mode: 3,
            },
            Message::Data {
                session: 7,
                offset: 123_456,
                bytes: (0..38).collect(),
            },
            Message::Ack(Ack {
                session: 7,
                burst: 12,
                decoded: 0x0123_4567_89AB_CDEF,
                prefix: 99_999,
                mode: 4,
                snr_half_db: -9,
                wants_turn: true,
                has_data: true,
            }),
            Message::Disconnect {
                session: 7,
                from: a,
                to: b,
            },
            Message::DisconnectAccept {
                session: 7,
                from: b,
                to: a,
            },
            Message::Ident { from: b },
            Message::Turn {
                session: 7,
                mode: 5,
                more: true,
            },
            Message::Break {
                session: 7,
                has_data: false,
            },
            Message::Open {
                session: 7,
                from: a,
                to: b,
                top_mode: 9,
                token: 0x0123_4567_89AB_CDEF,
            },
            Message::Resume {
                session: 8,
                from: a,
                to: b,
                top_mode: 9,
                token: 0x0123_4567_89AB_CDEF,
                have: HAVE,
            },
            Message::ResumeAccept {
                session: 8,
                from: b,
                to: a,
                mode: 3,
                have: HAVE,
            },
            Message::ResumeRefuse {
                session: 8,
                from: b,
                to: a,
            },
        ]
    }

    #[test]
    fn every_message_round_trips() {
        for m in all() {
            let mut info = [0u8; 48];
            assert!(m.encode(&mut info), "{m:?}");
            assert_eq!(Message::decode(&info), Some(m.clone()));
        }
    }

    #[test]
    fn a_damaged_message_is_rejected() {
        for m in all().into_iter().skip(1) {
            let mut info = [0u8; 48];
            assert!(m.encode(&mut info));
            for i in 0..info.len() {
                let mut bad = info;
                bad[i] ^= 16;
                assert_eq!(Message::decode(&bad), None, "{m:?} byte {i}");
            }
        }
    }

    #[test]
    fn data_fills_a_codeword_exactly() {
        let info_len = 144;
        let m = Message::Data {
            session: 1,
            offset: 0,
            bytes: vec![0x5A; info_len - DATA_OVERHEAD],
        };
        let mut info = vec![0u8; info_len];
        assert!(m.encode(&mut info));
        assert_eq!(Message::decode(&info), Some(m));
        let too_long = Message::Data {
            session: 1,
            offset: 0,
            bytes: vec![1; info_len - DATA_OVERHEAD + 1],
        };
        assert!(!too_long.encode(&mut info));
    }

    fn hex(lines: &[&str]) -> Vec<u8> {
        lines
            .iter()
            .flat_map(|l| l.split_whitespace())
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    /// Test vectors from `docs/on-air-format.md` and
    /// `docs/on-air-format-v4.md`.
    #[test]
    fn matches_the_documented_vectors() {
        let (a, b) = calls();
        let vectors = [
            (
                Message::Connect {
                    session: 7,
                    from: a,
                    to: b,
                    top_mode: 9,
                },
                hex(&[
                    "01 07 4E 30 43 41 4C 4C 00 00 00 00 4B 31 41 4D",
                    "58 54 00 00 00 00 09 00 00 00 00 00 00 00 00 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 AB 80",
                ]),
            ),
            (
                Message::Ack(Ack {
                    session: 7,
                    burst: 3,
                    decoded: 0x0F,
                    prefix: 1200,
                    mode: 4,
                    snr_half_db: -9,
                    wants_turn: true,
                    has_data: false,
                }),
                hex(&[
                    "04 07 03 00 00 00 00 00 00 00 0F 00 00 04 B0 04",
                    "F7 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 1A 30",
                ]),
            ),
            (
                Message::Ident { from: b },
                hex(&[
                    "07 4B 31 41 4D 58 54 00 00 00 00 00 00 00 00 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 0C F9",
                ]),
            ),
            (
                Message::Data {
                    session: 7,
                    offset: 1200,
                    bytes: b"QTC 1 FN31".to_vec(),
                },
                hex(&[
                    "03 07 00 00 00 04 B0 0A 51 54 43 20 31 20 46 4E",
                    "33 31 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 60 E0",
                ]),
            ),
            (
                Message::Open {
                    session: 7,
                    from: a,
                    to: b,
                    top_mode: 9,
                    token: 0x0123_4567_89AB_CDEF,
                },
                hex(&[
                    "0A 07 4E 30 43 41 4C 4C 00 00 00 00 4B 31 41 4D",
                    "58 54 00 00 00 00 09 01 23 45 67 89 AB CD EF 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 7E F4",
                ]),
            ),
            (
                Message::Resume {
                    session: 8,
                    from: a,
                    to: b,
                    top_mode: 9,
                    token: 0x0123_4567_89AB_CDEF,
                    have: HAVE,
                },
                hex(&[
                    "0B 08 4E 30 43 41 4C 4C 00 00 00 00 4B 31 41 4D",
                    "58 54 00 00 00 00 09 01 23 45 67 89 AB CD EF 00",
                    "00 00 0A 9D 64 50 C5 00 00 00 00 00 00 00 58 C7",
                ]),
            ),
            (
                Message::ResumeAccept {
                    session: 8,
                    from: b,
                    to: a,
                    mode: 3,
                    have: HAVE,
                },
                hex(&[
                    "0C 08 4B 31 41 4D 58 54 00 00 00 00 4E 30 43 41",
                    "4C 4C 00 00 00 00 03 00 00 00 0A 9D 64 50 C5 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 B8 64",
                ]),
            ),
            (
                Message::ResumeRefuse {
                    session: 8,
                    from: b,
                    to: a,
                },
                hex(&[
                    "0D 08 4B 31 41 4D 58 54 00 00 00 00 4E 30 43 41",
                    "4C 4C 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
                    "00 00 00 00 00 00 00 00 00 00 00 00 00 00 0F A0",
                ]),
            ),
        ];
        for (message, bytes) in vectors {
            let mut info = vec![0u8; bytes.len()];
            assert!(message.encode(&mut info));
            assert_eq!(info, bytes, "{message:?}");
            assert_eq!(Message::decode(&bytes), Some(message));
        }
    }

    #[test]
    fn identification_is_readable_text() {
        let (a, _) = calls();
        let mut info = [0u8; 48];
        assert!(Message::Ident { from: a }.encode(&mut info));
        assert_eq!(&info[1..7], b"N0CALL");
    }
}
