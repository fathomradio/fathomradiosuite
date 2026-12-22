// SPDX-License-Identifier: MIT

//! What a station keeps so a broken session can go on later.
//!
//! A resumable session (on-air version 4) has a token the caller chose. A
//! [`Checkpoint`] holds the token, how much of each stream is through with a
//! CRC-32 over it, and the bytes the other station has not confirmed. When
//! the session is resumed each station says how much it has received and that
//! CRC-32, and the other one goes on from there only if it matches what it
//! sent.

use alloc::vec::Vec;

use crate::callsign::Callsign;
use crate::crc::{crc32, Crc32};
use crate::station::MAX_TRANSFER_BYTES;

const MAGIC: [u8; 4] = *b"FMRS";
const LAYOUT: u8 = 1;
/// Bytes of a saved checkpoint besides the unconfirmed data.
const FIXED_BYTES: usize = 4 + 1 + Callsign::LEN + 8 + 4 * 4 + 4;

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
    /// Bytes of the other station's stream passed on to the host.
    pub(crate) received: u32,
    /// CRC-32 so far of those bytes.
    pub(crate) received_crc: Crc32,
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
    /// Bytes of the other station's stream passed on to the host.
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

    /// Bytes of this station's stream the other one has confirmed.
    #[must_use]
    pub fn sent(&self) -> u32 {
        self.sent
    }

    /// Whether `stream` is this station's whole stream, as it was when the
    /// checkpoint was made. A host that sends a file again after a restart
    /// asks this first, so that a changed file is not mixed with the old one.
    #[must_use]
    pub fn matches_source(&self, stream: &[u8]) -> bool {
        stream
            .split_at_checked(self.sent as usize)
            .is_some_and(|(sent, rest)| crc32(sent) == self.sent_crc.value() && rest == self.unsent)
    }

    /// Bytes waiting that the other station has not confirmed.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.unsent.len()
    }

    /// Bytes of the other station's stream passed on to the host. A host
    /// that stored fewer has lost some, and must not resume.
    #[must_use]
    pub fn received(&self) -> u32 {
        self.received
    }

    /// This checkpoint moved on to where the other station says it is.
    /// `None` when that is outside what this station still holds, or its
    /// CRC-32 is not that of what was sent.
    pub(crate) fn moved_to(&self, received: u32, crc: u32) -> Option<Self> {
        let skip = received.checked_sub(self.sent)? as usize;
        let known = self.unsent.get(..skip)?;
        let mut sent_crc = self.sent_crc;
        sent_crc.update(known);
        (sent_crc.value() == crc).then(|| Self {
            sent: received,
            sent_crc,
            unsent: self.unsent[skip..].to_vec(),
            ..self.clone()
        })
    }

    /// The checkpoint as bytes, to save it. Ends with a CRC-32.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(FIXED_BYTES + self.unsent.len());
        out.extend_from_slice(&MAGIC);
        out.push(LAYOUT);
        out.extend_from_slice(&self.remote.to_field());
        out.extend_from_slice(&self.token.to_be_bytes());
        for n in [
            self.sent,
            self.sent_crc.value(),
            self.received,
            self.received_crc.value(),
        ] {
            out.extend_from_slice(&n.to_be_bytes());
        }
        out.extend_from_slice(&self.unsent);
        out.extend_from_slice(&crc32(&out).to_be_bytes());
        out
    }

    /// A checkpoint from [`Checkpoint::to_bytes`]. `None` if it is damaged,
    /// from another layout, or not one a station could have made.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let waiting = bytes.len().checked_sub(FIXED_BYTES)?;
        let (body, crc) = bytes.split_at(bytes.len() - 4);
        if crc32(body).to_be_bytes() != *crc || body[..4] != MAGIC || body[4] != LAYOUT {
            return None;
        }
        let (remote, rest) = body[5..].split_at(Callsign::LEN);
        let (token, rest) = rest.split_at(8);
        let (numbers, unsent) = rest.split_at(16);
        let number = |i: usize| {
            let at = &numbers[4 * i..4 * i + 4];
            u32::from_be_bytes([at[0], at[1], at[2], at[3]])
        };
        let token = u64::from_be_bytes(token.try_into().ok()?);
        let sent = number(0);
        if token == 0 || waiting > MAX_TRANSFER_BYTES || sent.checked_add(waiting as u32).is_none()
        {
            return None;
        }
        Some(Self {
            remote: Callsign::from_field(remote)?,
            token,
            sent,
            sent_crc: Crc32::from_value(number(1)),
            unsent: unsent.to_vec(),
            received: number(2),
            received_crc: Crc32::from_value(number(3)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Checkpoint;
    use crate::crc::{crc32, Crc32};
    use crate::Callsign;

    fn sample() -> Checkpoint {
        let mut sent_crc = Crc32::new();
        sent_crc.update(b"QTC 1 ");
        Checkpoint {
            remote: Callsign::new("K1AMXT").unwrap(),
            token: 0x0123_4567_89AB_CDEF,
            sent: 6,
            sent_crc,
            unsent: b"FN31 and more".to_vec(),
            received: 0,
            received_crc: Crc32::new(),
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
    }

    #[test]
    fn it_moves_on_only_over_the_same_bytes() {
        let c = sample();
        assert!(c.matches_source(b"QTC 1 FN31 and more"));
        for changed in [
            &b"QTC 2 FN31 and more"[..],
            b"QTC 1 FN32 and more",
            b"QTC 1 FN31",
            b"QTC",
        ] {
            assert!(!c.matches_source(changed));
        }
        let moved = c.moved_to(10, crc32(b"QTC 1 FN31")).unwrap();
        assert_eq!((moved.sent, &moved.unsent[..]), (10, &b" and more"[..]));
        assert_eq!(c.moved_to(6, crc32(b"QTC 1 ")), Some(c.clone()));
        // Other bytes, fewer than were confirmed, more than were sent.
        assert_eq!(c.moved_to(10, crc32(b"QTC 1 FN32")), None);
        assert_eq!(c.moved_to(5, crc32(b"QTC 1")), None);
        assert_eq!(c.moved_to(20, 0), None);
    }
}
