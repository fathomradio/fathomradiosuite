// SPDX-License-Identifier: GPL-2.0-or-later

//! Packets carried in fixed-size units, such as the information bytes
//! of FEC codewords.
//!
//! Each packet starts at the start of a unit and takes as many whole
//! units as it needs; the rest of its last unit is zeros. Units that
//! hold no packet are all zeros. A receiver finds packets by their
//! header, so nothing else marks where one starts. A unit that arrived
//! damaged loses the packet it belongs to, and only that packet: the
//! header of a packet says how many units it takes, so the next one is
//! found even when the rest of the packet is lost.

use alloc::vec::Vec;

use crate::header::{PacketHeader, HEADER_LEN};

/// Units a packet of `packet_len` bytes takes.
///
/// # Panics
///
/// If `unit` is zero.
#[must_use]
pub fn units_for(packet_len: usize, unit: usize) -> usize {
    packet_len.div_ceil(unit)
}

/// Append `packet` to `out`, padded with zeros to whole units.
///
/// # Panics
///
/// If `unit` is zero.
pub fn push_packet(packet: &[u8], unit: usize, out: &mut Vec<u8>) {
    out.extend_from_slice(packet);
    let padded = units_for(packet.len(), unit) * unit;
    out.resize(out.len() + padded - packet.len(), 0);
}

/// Counts from a [`Deframer`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeframeStats {
    /// Units taken in.
    pub units: u64,
    /// Units that arrived damaged.
    pub damaged_units: u64,
    /// Packets passed on whole.
    pub packets: u64,
    /// Packets whose header arrived but some later unit was damaged.
    pub lost_packets: u64,
}

/// Finds packets in a stream of units.
#[derive(Clone, Debug)]
pub struct Deframer {
    unit: usize,
    /// The packet being collected.
    pending: Vec<u8>,
    /// Its length, in bytes.
    packet_len: usize,
    /// Units still to come for it.
    remaining: usize,
    /// Whether every unit of it so far arrived intact.
    intact: bool,
    stats: DeframeStats,
}

impl Deframer {
    /// A deframer for units of `unit` bytes.
    ///
    /// # Panics
    ///
    /// If a unit cannot hold a packet header.
    #[must_use]
    pub fn new(unit: usize) -> Self {
        assert!(unit >= HEADER_LEN, "unit shorter than a packet header");
        Self {
            unit,
            pending: Vec::new(),
            packet_len: 0,
            remaining: 0,
            intact: false,
            stats: DeframeStats::default(),
        }
    }

    /// Counts so far.
    #[must_use]
    pub fn stats(&self) -> DeframeStats {
        self.stats
    }

    /// Take in the next unit, and whether it arrived intact. A finished
    /// packet, header and payload without padding, is appended to `out`
    /// and `true` returned.
    ///
    /// # Panics
    ///
    /// If `unit` is the wrong length.
    pub fn push(&mut self, unit: &[u8], intact: bool, out: &mut Vec<u8>) -> bool {
        assert_eq!(unit.len(), self.unit, "unit length");
        self.stats.units += 1;
        self.stats.damaged_units += u64::from(!intact);
        if self.remaining > 0 {
            self.remaining -= 1;
            self.intact &= intact;
            if self.intact {
                self.pending.extend_from_slice(unit);
            }
            return self.remaining == 0 && self.complete(out);
        }
        if !intact {
            return false;
        }
        let Ok(header) = PacketHeader::from_bytes(unit) else {
            return false;
        };
        self.packet_len = HEADER_LEN + usize::from(header.payload_len);
        self.remaining = units_for(self.packet_len, self.unit) - 1;
        self.intact = true;
        self.pending.clear();
        self.pending.extend_from_slice(unit);
        self.remaining == 0 && self.complete(out)
    }

    fn complete(&mut self, out: &mut Vec<u8>) -> bool {
        if self.intact {
            out.extend_from_slice(&self.pending[..self.packet_len]);
            self.stats.packets += 1;
        } else {
            self.stats.lost_packets += 1;
        }
        self.intact
    }
}

#[cfg(test)]
mod tests {
    use super::{push_packet, units_for, Deframer};
    use crate::header::{HeaderFlags, PacketHeader, HEADER_LEN, VERSION};

    fn packet(seed: u32, payload_len: u16) -> Vec<u8> {
        let header = PacketHeader {
            version: VERSION,
            flags: HeaderFlags::empty(),
            transfer_id: 9,
            seed,
            data_size: 1000,
            symbol_size: payload_len,
            payload_len,
        };
        let mut bytes = header.to_bytes().to_vec();
        bytes.extend((0..payload_len).map(|i| (i as u32 * 7 + seed) as u8));
        bytes
    }

    #[test]
    fn packets_of_one_and_several_units() {
        assert_eq!(units_for(HEADER_LEN, 48), 1);
        assert_eq!(units_for(100, 48), 3);
        for payload in [20u16, 100] {
            let unit = 48;
            let mut stream = Vec::new();
            let sent: Vec<Vec<u8>> = (0..4).map(|s| packet(s, payload)).collect();
            for p in &sent {
                push_packet(p, unit, &mut stream);
            }
            // Idle units between bursts are skipped.
            stream.extend(std::iter::repeat_n(0, unit * 2));
            let mut deframer = Deframer::new(unit);
            let mut got = Vec::new();
            let mut out = Vec::new();
            for chunk in stream.chunks(unit) {
                if deframer.push(chunk, true, &mut out) {
                    got.push(std::mem::take(&mut out));
                }
            }
            assert_eq!(got, sent);
            assert_eq!(deframer.stats().packets, 4);
        }
    }

    #[test]
    fn a_damaged_unit_loses_only_its_packet() {
        let unit = 48;
        let sent: Vec<Vec<u8>> = (0..4).map(|s| packet(s, 100)).collect();
        let mut stream = Vec::new();
        for p in &sent {
            push_packet(p, unit, &mut stream);
        }
        let per = units_for(sent[0].len(), unit);
        // Damage the second unit of packet 1 and the first unit of
        // packet 2.
        let damaged = [per + 1, 2 * per];
        let mut deframer = Deframer::new(unit);
        let mut got = Vec::new();
        let mut out = Vec::new();
        for (i, chunk) in stream.chunks(unit).enumerate() {
            if deframer.push(chunk, !damaged.contains(&i), &mut out) {
                got.push(std::mem::take(&mut out));
            }
        }
        assert_eq!(got, [sent[0].clone(), sent[3].clone()]);
        let stats = deframer.stats();
        assert_eq!(stats.lost_packets, 1);
        assert_eq!(stats.damaged_units, 2);
    }
}
