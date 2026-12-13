// SPDX-License-Identifier: GPL-2.0-or-later

//! Sending a transfer as packets, and putting transfers back together.
//!
//! A [`Sender`] turns transfer data into packets. A [`Receiver`] takes
//! packets from any number of transfers, in any order, decodes each
//! block, and hands back each file once all its blocks are in. The
//! bookkeeping a receiver needs, apart from the block decoders, is in
//! [`TransferTable`], so a caller can run the block decoders elsewhere,
//! such as on other threads.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;

use crate::data::{self, DataError, ReceivedFile};
use crate::fountain::{
    Absorbed, BlockDecoder, BlockEncoder, Layout, LayoutError, SymbolId, MAX_ESI,
};
use crate::header::{HeaderError, HeaderFlags, PacketHeader, HEADER_LEN, VERSION};

/// Transfers a receiver works on at once. When another one starts, the
/// one heard from least recently is dropped.
pub const MAX_ACTIVE_TRANSFERS: usize = 8;

/// Finished transfers a receiver remembers, so their late packets are
/// ignored instead of starting the transfer again.
pub const FINISHED_MEMORY: usize = 64;

/// Why a packet was not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketError {
    /// The header is malformed.
    Header(HeaderError),
    /// The payload length differs from the symbol size or from the
    /// bytes that follow the header.
    Length,
    /// The data size and symbol size give no valid layout.
    Layout(LayoutError),
    /// The symbol names a block the transfer does not have.
    Block,
}

/// A packet that passed every check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet<'a> {
    /// The header.
    pub header: PacketHeader,
    /// How the transfer splits into blocks.
    pub layout: Layout,
    /// Which encoding symbol the payload is.
    pub symbol: SymbolId,
    /// The encoding symbol.
    pub payload: &'a [u8],
}

impl<'a> Packet<'a> {
    /// Check a packet, header and payload.
    ///
    /// # Errors
    ///
    /// If anything in it is inconsistent.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, PacketError> {
        let header = PacketHeader::from_bytes(bytes).map_err(PacketError::Header)?;
        let payload = &bytes[HEADER_LEN..];
        if header.payload_len != header.symbol_size || payload.len() != header.payload_len.into() {
            return Err(PacketError::Length);
        }
        let layout = Layout::new(header.data_size, header.symbol_size.into())
            .map_err(PacketError::Layout)?;
        let symbol = SymbolId::from_seed(header.seed);
        if usize::from(symbol.block) >= layout.blocks() {
            return Err(PacketError::Block);
        }
        Ok(Self {
            header,
            layout,
            symbol,
            payload,
        })
    }
}

/// Turns transfer data into packets.
#[derive(Clone, Debug)]
pub struct Sender {
    transfer_id: u32,
    flags: HeaderFlags,
    layout: Layout,
    encoders: Vec<BlockEncoder>,
}

impl Sender {
    /// Send `data`, built with [`data::build`] along with `flags`, as
    /// transfer `transfer_id` in symbols of `symbol_size` bytes.
    ///
    /// # Errors
    ///
    /// If the data or symbol size is empty, or too large for one
    /// transfer or for a packet.
    pub fn new(
        transfer_id: u32,
        data: &[u8],
        flags: HeaderFlags,
        symbol_size: usize,
    ) -> Result<Self, LayoutError> {
        if symbol_size > usize::from(u16::MAX) {
            return Err(LayoutError::TooLarge);
        }
        let layout = Layout::new(data.len() as u64, symbol_size)?;
        let encoders = (0..layout.blocks())
            .map(|b| {
                BlockEncoder::new(
                    transfer_id,
                    b as u8,
                    &data[layout.block_bytes(b)],
                    layout.block_symbols(b),
                    symbol_size,
                )
            })
            .collect();
        Ok(Self {
            transfer_id,
            flags,
            layout,
            encoders,
        })
    }

    /// The transfer's identifier.
    #[must_use]
    pub fn transfer_id(&self) -> u32 {
        self.transfer_id
    }

    /// How the data splits into blocks.
    #[must_use]
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Length of every packet, header included.
    #[must_use]
    pub fn packet_len(&self) -> usize {
        HEADER_LEN + self.layout.symbol_size()
    }

    /// Packets that carry the data once, as source symbols, plus
    /// `overhead_percent` percent more of repair symbols. Every block
    /// gets the same number of packets, enough for the largest one.
    #[must_use]
    pub fn packets_for(&self, overhead_percent: u32) -> u64 {
        let k = self.layout.max_block_symbols() as u64;
        let rounds = (k * (100 + u64::from(overhead_percent))).div_ceil(100);
        rounds.min(u64::from(MAX_ESI) + 1) * self.layout.blocks() as u64
    }

    /// Append packet `n` of the send order to `out`.
    ///
    /// Packets take the blocks in turn. Round `r` sends encoding symbol
    /// `r` of every block, so the source symbols go first and repair
    /// symbols follow, without end.
    ///
    /// # Panics
    ///
    /// If `n` runs past the last encoding symbol index.
    pub fn packet(&mut self, n: u64, out: &mut Vec<u8>) {
        let blocks = self.layout.blocks() as u64;
        let esi = u32::try_from(n / blocks)
            .ok()
            .filter(|&e| e <= MAX_ESI)
            .expect("packet number out of range");
        let symbol = SymbolId {
            block: (n % blocks) as u8,
            esi,
        };
        let t = self.layout.symbol_size();
        let header = PacketHeader {
            version: VERSION,
            flags: self.flags,
            transfer_id: self.transfer_id,
            seed: symbol.to_seed(),
            data_size: self.layout.data_size(),
            symbol_size: t as u16,
            payload_len: t as u16,
        };
        out.extend_from_slice(&header.to_bytes());
        let start = out.len();
        out.resize(start + t, 0);
        self.encoders[usize::from(symbol.block)].encode(esi, &mut out[start..]);
    }
}

/// Collects the decoded blocks of one transfer.
#[derive(Clone, Debug)]
struct Assembly {
    transfer_id: u32,
    flags: HeaderFlags,
    layout: Layout,
    blocks: Vec<Option<Vec<u8>>>,
    missing: usize,
    last_heard: u64,
}

impl Assembly {
    fn matches(&self, packet: &Packet<'_>) -> bool {
        self.flags == packet.header.flags && self.layout == packet.layout
    }

    fn finish(self) -> Result<ReceivedFile, DataError> {
        let mut data = Vec::with_capacity(self.layout.data_size() as usize);
        for (b, block) in self.blocks.into_iter().enumerate() {
            let block = block.expect("complete");
            data.extend_from_slice(&block[..self.layout.block_bytes(b).len()]);
        }
        data::parse(&data, self.flags)
    }
}

/// What to do with a packet, from [`TransferTable::admit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Pass the symbol to the decoder for its block, creating one with
    /// [`Layout::block_symbols`] source symbols if needed. `evicted`
    /// names a transfer dropped to make room; its decoders should go.
    Decode {
        /// A transfer dropped to make room for this one.
        evicted: Option<u32>,
    },
    /// The transfer has finished.
    Finished,
    /// The block has already been decoded.
    BlockDone,
    /// The packet disagrees with earlier packets of its transfer about
    /// its size or flags.
    Mismatch,
}

/// A transfer that has finished, successfully or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completed {
    /// The transfer.
    pub transfer_id: u32,
    /// The file, or why it could not be read.
    pub result: Result<ReceivedFile, DataError>,
}

/// The transfers a receiver is working on, apart from their block
/// decoders.
#[derive(Clone, Debug, Default)]
pub struct TransferTable {
    active: Vec<Assembly>,
    finished: VecDeque<u32>,
    clock: u64,
}

impl TransferTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Transfers in progress.
    #[must_use]
    pub fn active(&self) -> usize {
        self.active.len()
    }

    /// Whether admitting `packet` would drop another transfer to make
    /// room for its own.
    #[must_use]
    pub fn would_evict(&self, packet: &Packet<'_>) -> bool {
        let id = packet.header.transfer_id;
        self.active.len() >= MAX_ACTIVE_TRANSFERS
            && !self.finished.contains(&id)
            && !self.active.iter().any(|a| a.transfer_id == id)
    }

    /// Decide what to do with `packet`, starting its transfer if it is
    /// new.
    pub fn admit(&mut self, packet: &Packet<'_>) -> Admission {
        let id = packet.header.transfer_id;
        if self.finished.contains(&id) {
            return Admission::Finished;
        }
        self.clock += 1;
        let clock = self.clock;
        if let Some(assembly) = self.active.iter_mut().find(|a| a.transfer_id == id) {
            if !assembly.matches(packet) {
                return Admission::Mismatch;
            }
            assembly.last_heard = clock;
            return if assembly.blocks[usize::from(packet.symbol.block)].is_some() {
                Admission::BlockDone
            } else {
                Admission::Decode { evicted: None }
            };
        }
        let mut evicted = None;
        if self.active.len() >= MAX_ACTIVE_TRANSFERS {
            let oldest = (0..self.active.len())
                .min_by_key(|&i| self.active[i].last_heard)
                .expect("table is full");
            evicted = Some(self.active.swap_remove(oldest).transfer_id);
        }
        let blocks = packet.layout.blocks();
        self.active.push(Assembly {
            transfer_id: id,
            flags: packet.header.flags,
            layout: packet.layout,
            blocks: vec![None; blocks],
            missing: blocks,
            last_heard: clock,
        });
        Admission::Decode { evicted }
    }

    /// Hand in decoded block `block` of `transfer_id`, `k` symbols end
    /// to end. When it is the transfer's last block, the transfer
    /// finishes and is returned. A block of a transfer no longer active
    /// is ignored.
    pub fn block_done(&mut self, transfer_id: u32, block: u8, data: Vec<u8>) -> Option<Completed> {
        let index = self
            .active
            .iter()
            .position(|a| a.transfer_id == transfer_id)?;
        let assembly = &mut self.active[index];
        let slot = &mut assembly.blocks[usize::from(block)];
        if slot.is_none() {
            *slot = Some(data);
            assembly.missing -= 1;
        }
        if assembly.missing > 0 {
            return None;
        }
        let assembly = self.active.swap_remove(index);
        if self.finished.len() >= FINISHED_MEMORY {
            self.finished.pop_front();
        }
        self.finished.push_back(transfer_id);
        Some(Completed {
            transfer_id,
            result: assembly.finish(),
        })
    }
}

/// Counts from a [`Receiver`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReceiveStats {
    /// Packets taken in.
    pub packets: u64,
    /// Packets that failed their checks.
    pub rejected: u64,
    /// Packets that added information to a block.
    pub useful: u64,
    /// Packets of finished transfers or blocks, or that repeated what a
    /// block already had.
    pub redundant: u64,
    /// Transfers dropped to make room for others.
    pub evicted: u64,
}

/// Receives any number of transfers on the caller's thread.
#[derive(Clone, Debug, Default)]
pub struct Receiver {
    table: TransferTable,
    decoders: BTreeMap<(u32, u8), BlockDecoder>,
    stats: ReceiveStats,
}

impl Receiver {
    /// A receiver with no transfers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts so far.
    #[must_use]
    pub fn stats(&self) -> ReceiveStats {
        self.stats
    }

    /// Take in one packet, header and payload. Returns the transfer it
    /// finished, if any.
    ///
    /// # Errors
    ///
    /// If the packet fails its checks.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Option<Completed>, PacketError> {
        self.stats.packets += 1;
        let packet = match Packet::parse(bytes) {
            Ok(packet) => packet,
            Err(e) => {
                self.stats.rejected += 1;
                return Err(e);
            }
        };
        match self.table.admit(&packet) {
            Admission::Decode { evicted } => {
                if let Some(old) = evicted {
                    self.stats.evicted += 1;
                    self.forget(old);
                }
            }
            Admission::Mismatch => {
                self.stats.rejected += 1;
                return Ok(None);
            }
            Admission::Finished | Admission::BlockDone => {
                self.stats.redundant += 1;
                return Ok(None);
            }
        }
        let id = packet.header.transfer_id;
        let block = packet.symbol.block;
        let decoder = self.decoders.entry((id, block)).or_insert_with(|| {
            BlockDecoder::new(
                id,
                block,
                packet.layout.block_symbols(block.into()),
                packet.layout.symbol_size(),
            )
        });
        match decoder.push(packet.symbol.esi, packet.payload) {
            Absorbed::Useful => self.stats.useful += 1,
            Absorbed::Redundant => self.stats.redundant += 1,
        }
        let Some(data) = decoder.solve() else {
            return Ok(None);
        };
        self.decoders.remove(&(id, block));
        let completed = self.table.block_done(id, block, data);
        if completed.is_some() {
            self.forget(id);
        }
        Ok(completed)
    }

    fn forget(&mut self, transfer_id: u32) {
        let keys: Vec<(u32, u8)> = self
            .decoders
            .range((transfer_id, 0)..=(transfer_id, u8::MAX))
            .map(|(&key, _)| key)
            .collect();
        for key in keys {
            self.decoders.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Admission, Packet, PacketError, Receiver, Sender, TransferTable, MAX_ACTIVE_TRANSFERS,
    };
    use crate::data::{build, BuildOptions, SignatureStatus, SigningKey};
    use crate::fountain::{LayoutError, SymbolId};
    use crate::header::{HeaderError, HEADER_LEN};

    fn file(len: usize, seed: u32) -> Vec<u8> {
        let mut state = seed | 1;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect()
    }

    fn sender(id: u32, contents: &[u8], symbol_size: usize) -> Sender {
        let (data, flags) = build(contents, "f.bin", "N0CALL", BuildOptions::default()).unwrap();
        Sender::new(id, &data, flags, symbol_size).unwrap()
    }

    #[test]
    fn packets_check_their_fields() {
        let mut s = sender(5, &file(500, 1), 64);
        let mut bytes = Vec::new();
        s.packet(0, &mut bytes);
        assert_eq!(bytes.len(), s.packet_len());
        let packet = Packet::parse(&bytes).unwrap();
        assert_eq!(packet.symbol, SymbolId { block: 0, esi: 0 });
        assert_eq!(packet.payload.len(), 64);

        assert_eq!(
            Packet::parse(&bytes[..bytes.len() - 1]),
            Err(PacketError::Length)
        );
        let mut damaged = bytes.clone();
        damaged[9] ^= 4;
        assert_eq!(
            Packet::parse(&damaged),
            Err(PacketError::Header(HeaderError::BadChecksum))
        );
        assert_eq!(
            Sender::new(1, &[], s.flags, 10).err(),
            Some(LayoutError::Empty)
        );
        assert_eq!(
            Sender::new(1, &[1], s.flags, 70_000).err(),
            Some(LayoutError::TooLarge)
        );
        assert!(bytes.len() > HEADER_LEN);
    }

    #[test]
    fn a_file_survives_lost_packets() {
        let contents = file(20_000, 2);
        let key = SigningKey::from_seed(&[3; 32]);
        let options = BuildOptions {
            compress: true,
            signing_key: Some(&key),
        };
        let (data, flags) = build(&contents, "f.bin", "K1AMXT", options).unwrap();
        let mut sender = Sender::new(77, &data, flags, 100).unwrap();
        let total = sender.packets_for(50);
        let mut receiver = Receiver::new();
        let mut done = None;
        let mut bytes = Vec::new();
        for n in 0..total {
            // Lose one packet in five.
            if n % 5 == 2 {
                continue;
            }
            bytes.clear();
            sender.packet(n, &mut bytes);
            if let Some(c) = receiver.push(&bytes).unwrap() {
                done = Some((n, c));
                break;
            }
        }
        let (n, completed) = done.expect("recovered");
        assert!(n < total);
        assert_eq!(completed.transfer_id, 77);
        let got = completed.result.unwrap();
        assert_eq!(got.contents, contents);
        assert_eq!(got.station, "K1AMXT");
        assert_eq!(got.signature, SignatureStatus::Valid(key.public_key()));
        // Late packets of a finished transfer are ignored.
        bytes.clear();
        sender.packet(n + 1, &mut bytes);
        assert_eq!(receiver.push(&bytes), Ok(None));
        let stats = receiver.stats();
        assert_eq!(stats.useful, sender.layout().symbols() as u64);
    }

    #[test]
    fn several_blocks_and_transfers_at_once() {
        // 300 KB in 100-byte symbols: three blocks.
        let big = file(300_000, 3);
        let small = file(3_000, 4);
        let mut a = sender(1, &big, 100);
        let mut b = sender(2, &small, 100);
        assert_eq!(a.layout().blocks(), 3);
        let mut receiver = Receiver::new();
        let mut done = Vec::new();
        let mut bytes = Vec::new();
        for n in 0..a.packets_for(20) {
            for (s, skip) in [(&mut a, 7), (&mut b, 3)] {
                if n % skip == 1 {
                    continue;
                }
                bytes.clear();
                s.packet(n, &mut bytes);
                if let Some(c) = receiver.push(&bytes).unwrap() {
                    done.push(c);
                }
            }
        }
        assert_eq!(done.len(), 2);
        assert_eq!(done[0].transfer_id, 2);
        assert_eq!(done[0].result.as_ref().unwrap().contents, small);
        assert_eq!(done[1].result.as_ref().unwrap().contents, big);
    }

    #[test]
    fn the_table_drops_the_quietest_transfer() {
        let mut table = TransferTable::new();
        let mut senders: Vec<Sender> = (0..=MAX_ACTIVE_TRANSFERS as u32)
            .map(|id| sender(id, &file(200, id), 50))
            .collect();
        let mut bytes = Vec::new();
        for s in &mut senders[..MAX_ACTIVE_TRANSFERS] {
            bytes.clear();
            s.packet(0, &mut bytes);
            let packet = Packet::parse(&bytes).unwrap();
            assert_eq!(table.admit(&packet), Admission::Decode { evicted: None });
        }
        // Hear from transfer 0 again, so transfer 1 is the quietest.
        bytes.clear();
        senders[0].packet(1, &mut bytes);
        let packet = Packet::parse(&bytes).unwrap();
        assert_eq!(table.admit(&packet), Admission::Decode { evicted: None });
        bytes.clear();
        senders[MAX_ACTIVE_TRANSFERS].packet(0, &mut bytes);
        let packet = Packet::parse(&bytes).unwrap();
        assert_eq!(table.admit(&packet), Admission::Decode { evicted: Some(1) });
        assert_eq!(table.active(), MAX_ACTIVE_TRANSFERS);
        // A packet that disagrees about the size is refused.
        let mut other = sender(0, &file(900, 9), 50);
        bytes.clear();
        other.packet(0, &mut bytes);
        let packet = Packet::parse(&bytes).unwrap();
        assert_eq!(table.admit(&packet), Admission::Mismatch);
    }
}
