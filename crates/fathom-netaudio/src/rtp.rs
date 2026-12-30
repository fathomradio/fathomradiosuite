// SPDX-License-Identifier: GPL-2.0-or-later

//! RTP data packets, RFC 3550 section 5.1.

/// The fixed part of the header.
const HEADER: usize = 12;

/// One data packet. The payload is as it was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet<'a> {
    pub payload_type: u8,
    /// The first packet after a pause of the sender.
    pub marker: bool,
    pub sequence: u16,
    /// Counts samples of one channel.
    pub timestamp: u32,
    /// The sender's own random number.
    pub ssrc: u32,
    pub payload: &'a [u8],
}

impl<'a> Packet<'a> {
    /// Nothing when the octets are no RTP data packet of version 2.
    #[must_use]
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let (head, mut rest) = bytes.split_at_checked(HEADER)?;
        if head[0] >> 6 != 2 {
            return None;
        }
        rest = rest.get(4 * usize::from(head[0] & 0x0F)..)?;
        if head[0] & 0x10 != 0 {
            let words = u16::from_be_bytes([*rest.get(2)?, *rest.get(3)?]);
            rest = rest.get(4 + 4 * usize::from(words)..)?;
        }
        if head[0] & 0x20 != 0 {
            let padding = usize::from(*rest.last()?);
            if padding == 0 {
                return None;
            }
            rest = &rest[..rest.len().checked_sub(padding)?];
        }
        let payload_type = head[1] & 0x7F;
        // Control packets on the same port would read as these.
        if (72..=76).contains(&payload_type) {
            return None;
        }
        let four =
            |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        Some(Self {
            payload_type,
            marker: head[1] & 0x80 != 0,
            sequence: u16::from_be_bytes([head[2], head[3]]),
            timestamp: four(4),
            ssrc: four(8),
            payload: rest,
        })
    }

    /// The octets to send.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER + self.payload.len());
        out.push(2 << 6);
        out.push(u8::from(self.marker) << 7 | (self.payload_type & 0x7F));
        out.extend(self.sequence.to_be_bytes());
        out.extend(self.timestamp.to_be_bytes());
        out.extend(self.ssrc.to_be_bytes());
        out.extend(self.payload);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Packet<'static> = Packet {
        payload_type: 96,
        marker: true,
        sequence: 0x1234,
        timestamp: 0x5566_7788,
        ssrc: 0x99AA_BBCC,
        payload: &[1, 2, 3, 4],
    };

    #[test]
    fn a_packet_has_the_octets_of_the_standard_and_reads_back() {
        let bytes = PLAIN.write();
        assert_eq!(
            bytes,
            [0x80, 0xE0, 0x12, 0x34, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 1, 2, 3, 4]
        );
        assert_eq!(Packet::read(&bytes), Some(PLAIN));
    }

    #[test]
    fn contributors_an_extension_and_padding_are_stepped_over() {
        let mut bytes = PLAIN.write();
        bytes.truncate(HEADER);
        bytes[0] = 0x80 | 0x20 | 0x10 | 2;
        bytes.extend([0; 8]); // two contributors
        bytes.extend([0xAB, 0xCD, 0, 1, 9, 9, 9, 9]); // an extension of one word
        bytes.extend([1, 2, 3, 4]);
        bytes.extend([0, 0, 3]); // padding, which counts itself
        assert_eq!(Packet::read(&bytes), Some(PLAIN));
        // Cut anywhere, it is refused or shorter, and never reads past the end.
        for end in 0..bytes.len() {
            let _ = Packet::read(&bytes[..end]);
        }
    }

    #[test]
    fn what_is_no_data_packet_is_refused() {
        let good = PLAIN.write();
        let with = |at: usize, value: u8| {
            let mut bytes = good.clone();
            bytes[at] = value;
            bytes
        };
        assert_eq!(Packet::read(&good[..11]), None);
        assert_eq!(Packet::read(&with(0, 0x40)), None, "version 1");
        assert_eq!(Packet::read(&with(1, 200)), None, "a sender report");
        assert_eq!(
            Packet::read(&with(0, 0x82)),
            None,
            "contributors past the end"
        );
        assert_eq!(
            Packet::read(&with(0, 0x90)),
            None,
            "an extension past the end"
        );
        let mut padded = with(0, 0xA0);
        padded[15] = 5;
        assert_eq!(Packet::read(&padded), None, "more padding than payload");
        padded[15] = 0;
        assert_eq!(Packet::read(&padded), None, "padding counts itself");
    }
}
