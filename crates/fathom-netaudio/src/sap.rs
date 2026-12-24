// SPDX-License-Identifier: MIT

//! Session announcements, RFC 2974.

use std::net::Ipv4Addr;
use std::time::Duration;

/// Announcements go to this port.
pub const PORT: u16 = 9_875;
/// The groups: the highest address of the local scope (RFC 2365), and the one
/// for sessions of the global scope.
pub const GROUPS: [Ipv4Addr; 2] = [
    Ipv4Addr::new(239, 255, 255, 255),
    Ipv4Addr::new(224, 2, 127, 254),
];

const KIND: &[u8] = b"application/sdp\0";
/// Bits that all announcers of one group share, each second.
const LIMIT: f64 = 4_000.0;

/// One announcement, or the end of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    pub source: Ipv4Addr,
    /// With `source`, tells this version of this session from all others.
    pub hash: u16,
    pub ended: bool,
    /// The description, or its `o=` line when the session ended.
    pub text: String,
}

impl Announcement {
    #[must_use]
    pub fn new(source: Ipv4Addr, text: String) -> Self {
        // A plain sum of the text, which changes with it. 0 has an old meaning.
        let hash = text.bytes().fold(0x811C_9DC5u32, |sum, b| {
            (sum ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
        Self {
            source,
            hash: ((hash >> 16) as u16 ^ hash as u16).max(1),
            ended: false,
            text,
        }
    }

    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut out = vec![1 << 5 | u8::from(self.ended) << 2, 0];
        out.extend(self.hash.to_be_bytes());
        out.extend(self.source.octets());
        out.extend(KIND);
        out.extend(self.text.as_bytes());
        out
    }

    /// Nothing for encrypted and compressed ones, for IPv6 senders, and for
    /// other kinds of description.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (head, rest) = bytes.split_at_checked(8)?;
        // Version 1. Address, encryption and compression bits are clear.
        if head[0] >> 5 != 1 || head[0] & 0b1_0011 != 0 {
            return None;
        }
        let hash = u16::from_be_bytes([head[2], head[3]]);
        let source = Ipv4Addr::new(head[4], head[5], head[6], head[7]);
        if hash == 0 || source.is_unspecified() {
            return None;
        }
        // A signature is stepped over. Nothing here relies on who signed.
        let rest = rest.get(4 * usize::from(head[1])..)?;
        let text = match rest.strip_prefix(KIND) {
            Some(text) => text,
            None if rest.starts_with(b"v=0") || rest.starts_with(b"o=") => rest,
            None => return None,
        };
        Some(Self {
            source,
            hash,
            ended: head[0] & 0b100 != 0,
            text: std::str::from_utf8(text).ok()?.to_string(),
        })
    }
}

/// Time to the next announcement: section 3.1, with `others` sessions heard in
/// the same group, `bytes` in this one, and `random` from 0 to 1.
#[must_use]
pub fn interval(others: usize, bytes: usize, random: f64) -> Duration {
    let base = (8.0 * (others + 1) as f64 * bytes as f64 / LIMIT).max(300.0);
    Duration::from_secs_f64(base + random.clamp(0.0, 1.0) * base * 2.0 / 3.0 - base / 3.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_announcement_has_the_octets_of_the_standard_and_reads_back() {
        let one = Announcement::new(Ipv4Addr::new(192, 168, 1, 30), "v=0\r\n".into());
        let bytes = one.write();
        assert_eq!(bytes[..2], [0x20, 0]);
        assert_eq!(bytes[4..8], [192, 168, 1, 30]);
        assert_eq!(&bytes[8..], b"application/sdp\0v=0\r\n");
        assert_eq!(Announcement::read(&bytes), Some(one.clone()));
        assert_ne!(
            one.hash,
            Announcement::new(one.source, "v=1\r\n".into()).hash
        );
        let end = Announcement {
            ended: true,
            text: "o=- 1 1 IN IP4 192.168.1.30".into(),
            ..one
        };
        assert_eq!(end.write()[0], 0x24);
        assert_eq!(Announcement::read(&end.write()), Some(end));
    }

    #[test]
    fn older_and_signed_ones_are_read_and_the_rest_is_left_alone() {
        let good = Announcement::new(Ipv4Addr::new(10, 0, 0, 1), "v=0\r\n".into());
        let mut short = good.write();
        short.drain(8..24);
        assert_eq!(
            Announcement::read(&short),
            Some(good.clone()),
            "no kind is named"
        );
        let mut signed = good.write();
        signed[1] = 1;
        signed.splice(8..8, [1, 2, 3, 4]);
        assert_eq!(Announcement::read(&signed), Some(good.clone()));
        for (at, value, what) in [
            (0, 0x40, "version 2"),
            (0, 0x30, "IPv6"),
            (0, 0x22, "encrypted"),
            (0, 0x21, "compressed"),
            (1, 200, "cut off"),
        ] {
            let mut bytes = good.write();
            bytes[at] = value;
            assert_eq!(Announcement::read(&bytes), None, "{what}");
        }
        let mut old = good.write();
        old[2..4].fill(0);
        assert_eq!(Announcement::read(&old), None, "no number");
        assert_eq!(Announcement::read(&good.write()[..7]), None);
    }

    #[test]
    fn announcements_are_rare() {
        assert_eq!(interval(0, 300, 0.0), Duration::from_secs(200));
        assert_eq!(interval(0, 300, 1.0), Duration::from_secs(400));
        assert_eq!(interval(999, 500, 0.5), Duration::from_secs(1_000));
    }
}
