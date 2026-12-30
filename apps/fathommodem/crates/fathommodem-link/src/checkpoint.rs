// SPDX-License-Identifier: GPL-2.0-or-later

//! What a station keeps so a broken session can go on later.
//!
//! A resumable session (on-air version 4) has a token the caller chose. A
//! [`Checkpoint`] holds the token, how much of each stream is through with a
//! CRC-32 over it, and the bytes the other station has not confirmed. When
//! the session is resumed each station says how much it has received and that
//! CRC-32, and the other one goes on from there only if it matches what it
//! sent.
//!
//! Those counts are of the stream as it goes on the air, in
//! [records](crate::record). Hosts are told how much of their own data that
//! is.

use alloc::vec::Vec;

use crate::callsign::Callsign;
use crate::crc::{crc32, Crc32};
use crate::record::{Records, Unpacker};

const MAGIC: [u8; 4] = *b"FMRS";
const LAYOUT: u8 = 2;

/// A broken or running session, as one station knows it.
///
/// It holds bytes of the host's own data, unencrypted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// The other station.
    pub remote: Callsign,
    /// The session's token, never 0.
    pub token: u64,
    /// Bytes of this station's stream the other one has confirmed.
    pub(crate) sent: u32,
    /// CRC-32 so far of those bytes.
    pub(crate) sent_crc: Crc32,
    /// This station's stream from `sent` on.
    pub(crate) unsent: Vec<u8>,
    /// The records in it.
    pub(crate) records: Records,
    /// Bytes of the other station's stream received in one piece.
    pub(crate) received: u32,
    /// CRC-32 so far of those bytes.
    pub(crate) received_crc: Crc32,
    /// How far they have been passed on to the host.
    pub(crate) unpacker: Unpacker,
}

/// Tells whether a saved [`Checkpoint`] is still good enough: it is while
/// the mark stays the same. What the other station has confirmed is left
/// out, because it says so again when the session is resumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionMark {
    /// The other station.
    pub remote: Callsign,
    /// The session's token.
    pub token: u64,
    /// Bytes of the other station's stream received in one piece.
    pub received: u32,
    /// Bytes of this station's stream so far, sent and waiting.
    pub end: u32,
}

impl Checkpoint {
    /// This checkpoint's mark.
    #[must_use]
    pub fn mark(&self) -> SessionMark {
        SessionMark {
            remote: self.remote,
            token: self.token,
            received: self.received,
            end: self.sent + self.unsent.len() as u32,
        }
    }

    /// Bytes of this station's data the other one has confirmed.
    #[must_use]
    pub fn sent(&self) -> u64 {
        self.records.done()
    }

    /// Bytes waiting that the other station has not confirmed.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.records.waiting()
    }

    /// Bytes of the other station's data passed on to the host. A host
    /// that stored fewer has lost some, and must not resume.
    #[must_use]
    pub fn received(&self) -> u64 {
        self.unpacker.total
    }

    /// This checkpoint moved on to where the other station says it is.
    /// `None` when that is outside what this station still holds, or its
    /// CRC-32 is not that of what was sent.
    pub(crate) fn moved_to(&self, received: u32, crc: u32) -> Option<Self> {
        let skip = received.checked_sub(self.sent)? as usize;
        let known = self.unsent.get(..skip)?;
        let mut sent_crc = self.sent_crc;
        sent_crc.update(known);
        if sent_crc.value() != crc {
            return None;
        }
        let mut records = self.records.clone();
        records.confirm(received);
        Some(Self {
            sent: received,
            sent_crc,
            unsent: self.unsent[skip..].to_vec(),
            records,
            ..self.clone()
        })
    }

    /// The checkpoint as bytes, to save it. Ends with a CRC-32.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.push(LAYOUT);
        out.extend_from_slice(&self.remote.to_field());
        for n in [self.token, self.records.done(), self.unpacker.total] {
            out.extend_from_slice(&n.to_be_bytes());
        }
        for n in [
            self.sent,
            self.sent_crc.value(),
            self.received,
            self.received_crc.value(),
            self.unpacker.partial.len() as u32,
            self.unsent.len() as u32,
            self.records.ends().len() as u32,
        ] {
            out.extend_from_slice(&n.to_be_bytes());
        }
        out.extend_from_slice(&self.unpacker.partial);
        out.extend_from_slice(&self.unsent);
        for (wire, data) in self.records.ends() {
            out.extend_from_slice(&wire.to_be_bytes());
            out.extend_from_slice(&data.to_be_bytes());
        }
        out.extend_from_slice(&crc32(&out).to_be_bytes());
        out
    }

    /// A checkpoint from [`Checkpoint::to_bytes`]. `None` if it is damaged,
    /// from another layout, or not one a station could have made.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (body, crc) = bytes.split_last_chunk::<4>()?;
        if crc32(body).to_be_bytes() != *crc {
            return None;
        }
        let mut r = Saved(body);
        if r.array()? != MAGIC || r.array()? != [LAYOUT] {
            return None;
        }
        let remote = Callsign::from_field(r.take(Callsign::LEN)?)?;
        let (token, done, total) = (r.long()?, r.long()?, r.long()?);
        let (sent, sent_crc) = (r.int()?, r.int()?);
        let (received, received_crc) = (r.int()?, r.int()?);
        let (partial, unsent, ends) = (r.int()?, r.int()?, r.int()?);
        let partial = r.take(partial as usize)?.to_vec();
        let end = sent.checked_add(unsent)?;
        let unsent = r.take(unsent as usize)?.to_vec();
        let ends = (0..ends)
            .map(|_| Some((r.int()?, r.long()?)))
            .collect::<Option<_>>()?;
        let records = Records::new(ends, done, sent, end)?;
        (token != 0 && r.0.is_empty()).then_some(Self {
            remote,
            token,
            sent,
            sent_crc: Crc32::from_value(sent_crc),
            unsent,
            records,
            received,
            received_crc: Crc32::from_value(received_crc),
            unpacker: Unpacker { partial, total },
        })
    }
}

/// Reads saved bytes in order.
struct Saved<'a>(&'a [u8]);

impl<'a> Saved<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn int(&mut self) -> Option<u32> {
        self.array().map(u32::from_be_bytes)
    }

    fn long(&mut self) -> Option<u64> {
        self.array().map(u64::from_be_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::Checkpoint;
    use crate::crc::{crc32, Crc32};
    use crate::record::{Records, Unpacker};
    use crate::Callsign;
    use alloc::vec;
    use alloc::vec::Vec;

    /// Two records, the first one through.
    fn sample() -> Checkpoint {
        let mut stream = Vec::new();
        let mut records = Records::default();
        records.push(b"QTC 1 ", 0, &mut stream);
        records.push(b"FN31 and more", 8, &mut stream);
        records.confirm(8);
        let mut sent_crc = Crc32::new();
        sent_crc.update(&stream[..8]);
        Checkpoint {
            remote: Callsign::new("K1AMXT").unwrap(),
            token: 0x0123_4567_89AB_CDEF,
            sent: 8,
            sent_crc,
            unsent: stream.split_off(8),
            records,
            received: 3,
            received_crc: Crc32::new(),
            unpacker: Unpacker {
                partial: vec![0, 9, b'7'],
                total: 0,
            },
        }
    }

    #[test]
    fn saved_bytes_come_back_and_damage_is_refused() {
        let saved = sample().to_bytes();
        assert_eq!(Checkpoint::from_bytes(&saved), Some(sample()));
        for i in 0..saved.len() {
            let mut bad = saved.clone();
            bad[i] ^= 1;
            assert_eq!(Checkpoint::from_bytes(&bad), None, "byte {i}");
            assert_eq!(Checkpoint::from_bytes(&saved[..i]), None, "length {i}");
        }
        // Whole, but the records do not fit the data.
        let mut wrong = sample();
        wrong.unsent.pop();
        assert_eq!(Checkpoint::from_bytes(&wrong.to_bytes()), None);
    }

    #[test]
    fn it_moves_on_only_over_the_same_bytes() {
        let c = sample();
        assert_eq!((c.sent(), c.waiting(), c.received()), (6, 13, 0));
        let on_air = b"\0\x06QTC 1 \0\x0DFN31 and more";
        // Part of a record is through, but not the host's data in it.
        let moved = c.moved_to(14, crc32(&on_air[..14])).unwrap();
        assert_eq!((moved.sent, &moved.unsent[..]), (14, &b" and more"[..]));
        assert_eq!((moved.sent(), moved.waiting()), (6, 13));
        let moved = c.moved_to(23, crc32(on_air)).unwrap();
        assert_eq!((moved.sent(), moved.waiting()), (19, 0));
        assert_eq!(c.moved_to(8, crc32(&on_air[..8])), Some(c.clone()));
        // Other bytes, fewer than were confirmed, more than were sent.
        assert_eq!(c.moved_to(14, crc32(b"\0\x06QTC 1 \0\x0DFN32")), None);
        assert_eq!(c.moved_to(7, crc32(&on_air[..7])), None);
        assert_eq!(c.moved_to(24, 0), None);
    }
}
