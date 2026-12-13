// SPDX-License-Identifier: GPL-2.0-or-later

//! Sending a file as packets, and putting files back together.
//!
//! A [`Sender`] turns a [`Prepared`] file into packets of a fixed size,
//! one per codeword: data packets with fountain encoding symbols, and
//! metadata packets that repeat the metadata record. A [`Receiver`]
//! takes packets from any number of files, in any order, decodes each
//! block, collects the record, and hands back each file once both are
//! complete. The bookkeeping a receiver needs, apart from the block
//! decoders, is in [`TransferTable`], so a caller can run the block
//! decoders elsewhere, such as on other threads.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;

use crate::fountain::{
    Absorbed, BlockDecoder, BlockEncoder, Layout, LayoutError, SymbolId, MAX_ESI,
};
use crate::meta::{self, DataError, Prepared, ReceivedFile};
use crate::packet::{DataPacket, MetaSegment, Packet, PacketError, DATA_OVERHEAD, META_OVERHEAD};

/// Files a receiver works on at once. When another one starts, the
/// one heard from least recently is dropped.
pub const MAX_ACTIVE_TRANSFERS: usize = 8;

/// Finished files a receiver remembers, so their late packets are
/// ignored instead of starting the file again.
pub const FINISHED_MEMORY: usize = 64;

/// Data packets between repeats of the metadata, in the order
/// [`Sender::unit`] gives. With four codewords to a frame this repeats
/// the metadata every eight frames.
pub const META_INTERVAL: u64 = 32;

/// Why a file cannot be sent in packets of the size asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// The content does not fit the fountain code.
    Layout(LayoutError),
    /// The packets are too small to carry a symbol, or the record needs
    /// more than 255 of them.
    Unit,
}

/// Turns a prepared file into packets.
#[derive(Clone, Debug)]
pub struct Sender {
    file_id: u32,
    layout: Layout,
    encoders: Vec<BlockEncoder>,
    unit: usize,
    meta: Vec<Vec<u8>>,
}

impl Sender {
    /// Send `file` in packets of `unit` bytes.
    ///
    /// # Errors
    ///
    /// If the content is empty or too large, or `unit` is too small.
    pub fn new(file: &Prepared, unit: usize) -> Result<Self, SendError> {
        if unit <= DATA_OVERHEAD || unit - DATA_OVERHEAD > usize::from(u16::MAX) {
            return Err(SendError::Unit);
        }
        let symbol_size = unit - DATA_OVERHEAD;
        let layout =
            Layout::new(file.content.len() as u64, symbol_size).map_err(SendError::Layout)?;
        let body = unit - META_OVERHEAD;
        let count = file.record.len().div_ceil(body);
        let count = u8::try_from(count).map_err(|_| SendError::Unit)?;
        let mut record = file.record.clone();
        record.resize(usize::from(count) * body, 0);
        let meta = record
            .chunks(body)
            .enumerate()
            .map(|(i, chunk)| {
                let mut packet = vec![0u8; unit];
                let ok = MetaSegment {
                    file_id: file.file_id,
                    index: i as u8,
                    count,
                    body: chunk,
                }
                .encode(&mut packet);
                debug_assert!(ok);
                packet
            })
            .collect();
        let encoders = (0..layout.blocks())
            .map(|b| {
                BlockEncoder::new(
                    file.file_id,
                    b as u8,
                    &file.content[layout.block_bytes(b)],
                    layout.block_symbols(b),
                    symbol_size,
                )
            })
            .collect();
        Ok(Self {
            file_id: file.file_id,
            layout,
            encoders,
            unit,
            meta,
        })
    }

    /// The file ID.
    #[must_use]
    pub fn file_id(&self) -> u32 {
        self.file_id
    }

    /// How the content splits into blocks.
    #[must_use]
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Length of every packet.
    #[must_use]
    pub fn unit_len(&self) -> usize {
        self.unit
    }

    /// Metadata packets in one copy of the record.
    #[must_use]
    pub fn meta_packets(&self) -> usize {
        self.meta.len()
    }

    /// Append metadata packet `i` to `out`.
    ///
    /// # Panics
    ///
    /// If `i` is not below [`Sender::meta_packets`].
    pub fn meta_packet(&self, i: usize, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.meta[i]);
    }

    /// Data packets that carry the content once, as source symbols, plus
    /// `overhead_percent` percent more of repair symbols. Every block
    /// gets the same number of packets, enough for the largest one.
    #[must_use]
    pub fn packets_for(&self, overhead_percent: u32) -> u64 {
        let k = self.layout.max_block_symbols() as u64;
        let rounds = (k * (100 + u64::from(overhead_percent))).div_ceil(100);
        rounds.min(u64::from(MAX_ESI) + 1) * self.layout.blocks() as u64
    }

    /// Append data packet `n` of the send order to `out`.
    ///
    /// Packets take the blocks in turn. Round `r` sends encoding symbol
    /// `r` of every block, so the source symbols go first and repair
    /// symbols follow, without end.
    ///
    /// # Panics
    ///
    /// If `n` runs past the last encoding symbol index.
    pub fn data_packet(&mut self, n: u64, out: &mut Vec<u8>) {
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
        let mut payload = vec![0u8; t];
        self.encoders[usize::from(symbol.block)].encode(esi, &mut payload);
        let start = out.len();
        out.resize(start + self.unit, 0);
        let ok = DataPacket {
            file_id: self.file_id,
            symbol,
            k: self.layout.block_symbols(symbol.block.into()) as u16,
            total_size: self.layout.data_size() as u32,
            payload: &payload,
        }
        .encode(&mut out[start..]);
        debug_assert!(ok);
    }

    /// Packets [`Sender::unit`] gives for the first `data` data packets,
    /// with the metadata repeats among them.
    #[must_use]
    pub fn units_for(&self, data: u64) -> u64 {
        data + self.meta.len() as u64 * data.div_ceil(META_INTERVAL).max(1)
    }

    /// Append packet `n` of a send order that starts with the metadata
    /// and repeats it before every [`META_INTERVAL`] data packets.
    pub fn unit(&mut self, n: u64, out: &mut Vec<u8>) {
        let segments = self.meta.len() as u64;
        let cycle = segments + META_INTERVAL;
        let (round, at) = (n / cycle, n % cycle);
        if at < segments {
            self.meta_packet(at as usize, out);
        } else {
            self.data_packet(round * META_INTERVAL + at - segments, out);
        }
    }
}

/// Collects the decoded blocks and the metadata of one file.
#[derive(Clone, Debug)]
struct Assembly {
    file_id: u32,
    /// Known once a data packet has arrived.
    layout: Option<Layout>,
    blocks: Vec<Option<Vec<u8>>>,
    missing_blocks: usize,
    segments: Vec<Option<Vec<u8>>>,
    missing_segments: usize,
    last_heard: u64,
}

impl Assembly {
    fn new(file_id: u32, clock: u64) -> Self {
        Self {
            file_id,
            layout: None,
            blocks: Vec::new(),
            missing_blocks: usize::MAX,
            segments: Vec::new(),
            missing_segments: usize::MAX,
            last_heard: clock,
        }
    }

    fn is_complete(&self) -> bool {
        self.missing_blocks == 0 && self.missing_segments == 0
    }

    fn finish(self) -> Result<ReceivedFile, DataError> {
        let layout = self.layout.expect("complete");
        let mut content = Vec::with_capacity(layout.data_size() as usize);
        for (b, block) in self.blocks.into_iter().enumerate() {
            let block = block.expect("complete");
            content.extend_from_slice(&block[..layout.block_bytes(b).len()]);
        }
        let record: Vec<u8> = self.segments.into_iter().flatten().flatten().collect();
        meta::finish(self.file_id, &record, &content)
    }
}

/// What to do with a data packet, from [`TransferTable::admit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Pass the symbol to the decoder for its block, creating one with
    /// `k` source symbols if needed. `evicted` names a file dropped to
    /// make room; its decoders should go.
    Decode {
        /// A file dropped to make room for this one.
        evicted: Option<u32>,
    },
    /// The file has finished.
    Finished,
    /// The block has already been decoded.
    BlockDone,
    /// The packet disagrees with earlier packets of its file about its
    /// sizes.
    Mismatch,
}

/// A file that has finished, successfully or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completed {
    /// The file ID.
    pub file_id: u32,
    /// The file, or why it could not be read.
    pub result: Result<ReceivedFile, DataError>,
}

/// The files a receiver is working on, apart from their block decoders.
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

    /// Files in progress.
    #[must_use]
    pub fn active(&self) -> usize {
        self.active.len()
    }

    /// Whether admitting a packet of `file_id` would drop another file
    /// to make room for its own.
    #[must_use]
    pub fn would_evict(&self, file_id: u32) -> bool {
        self.active.len() >= MAX_ACTIVE_TRANSFERS
            && !self.finished.contains(&file_id)
            && !self.active.iter().any(|a| a.file_id == file_id)
    }

    /// The assembly of `file_id`, started if new. Returns its index and
    /// any file dropped to make room, or `None` if the file finished.
    fn find(&mut self, file_id: u32) -> Option<(usize, Option<u32>)> {
        if self.finished.contains(&file_id) {
            return None;
        }
        self.clock += 1;
        let clock = self.clock;
        if let Some(i) = self.active.iter().position(|a| a.file_id == file_id) {
            self.active[i].last_heard = clock;
            return Some((i, None));
        }
        let mut evicted = None;
        if self.active.len() >= MAX_ACTIVE_TRANSFERS {
            let oldest = (0..self.active.len())
                .min_by_key(|&i| self.active[i].last_heard)
                .expect("table is full");
            evicted = Some(self.active.swap_remove(oldest).file_id);
        }
        self.active.push(Assembly::new(file_id, clock));
        Some((self.active.len() - 1, evicted))
    }

    /// Decide what to do with data packet `packet`, starting its file if
    /// it is new.
    pub fn admit(&mut self, packet: &DataPacket<'_>) -> Admission {
        let Ok(layout) = Layout::new(packet.total_size.into(), packet.payload.len()) else {
            return Admission::Mismatch;
        };
        let block = usize::from(packet.symbol.block);
        if block >= layout.blocks() || layout.block_symbols(block) != usize::from(packet.k) {
            return Admission::Mismatch;
        }
        let Some((i, evicted)) = self.find(packet.file_id) else {
            return Admission::Finished;
        };
        let assembly = &mut self.active[i];
        match assembly.layout {
            Some(known) if known != layout => return Admission::Mismatch,
            Some(_) => {}
            None => {
                assembly.layout = Some(layout);
                assembly.blocks = vec![None; layout.blocks()];
                assembly.missing_blocks = layout.blocks();
            }
        }
        if assembly.blocks[block].is_some() {
            Admission::BlockDone
        } else {
            Admission::Decode { evicted }
        }
    }

    /// Hand in metadata packet `segment`. Returns any file dropped to
    /// make room, and the file this packet finished.
    pub fn admit_meta(&mut self, segment: &MetaSegment<'_>) -> (Option<u32>, Option<Completed>) {
        let Some((i, evicted)) = self.find(segment.file_id) else {
            return (None, None);
        };
        let assembly = &mut self.active[i];
        let count = usize::from(segment.count);
        if assembly.segments.is_empty() {
            assembly.segments = vec![None; count];
            assembly.missing_segments = count;
        }
        if assembly.segments.len() != count {
            return (evicted, None);
        }
        let slot = &mut assembly.segments[usize::from(segment.index)];
        if slot.is_none() {
            *slot = Some(segment.body.to_vec());
            assembly.missing_segments -= 1;
        }
        (evicted, self.try_finish(i))
    }

    /// Hand in decoded block `block` of `file_id`, `k` symbols end to
    /// end. When it completes the file, the file finishes and is
    /// returned. A block of a file no longer active is ignored.
    pub fn block_done(&mut self, file_id: u32, block: u8, data: Vec<u8>) -> Option<Completed> {
        let index = self.active.iter().position(|a| a.file_id == file_id)?;
        let assembly = &mut self.active[index];
        let slot = assembly.blocks.get_mut(usize::from(block))?;
        if slot.is_none() {
            *slot = Some(data);
            assembly.missing_blocks -= 1;
        }
        self.try_finish(index)
    }

    fn try_finish(&mut self, index: usize) -> Option<Completed> {
        if !self.active[index].is_complete() {
            return None;
        }
        let assembly = self.active.swap_remove(index);
        let file_id = assembly.file_id;
        if self.finished.len() >= FINISHED_MEMORY {
            self.finished.pop_front();
        }
        self.finished.push_back(file_id);
        Some(Completed {
            file_id,
            result: assembly.finish(),
        })
    }
}

/// Counts from a [`Receiver`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReceiveStats {
    /// Packets taken in, fill not counted.
    pub packets: u64,
    /// Packets that failed their checks.
    pub rejected: u64,
    /// Metadata packets.
    pub meta: u64,
    /// Data packets that added information to a block.
    pub useful: u64,
    /// Data packets of finished files or blocks, or that repeated what a
    /// block already had.
    pub redundant: u64,
    /// Files dropped to make room for others.
    pub evicted: u64,
}

/// Receives any number of files on the caller's thread.
#[derive(Clone, Debug, Default)]
pub struct Receiver {
    table: TransferTable,
    decoders: BTreeMap<(u32, u8), BlockDecoder>,
    stats: ReceiveStats,
}

impl Receiver {
    /// A receiver with no files.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts so far.
    #[must_use]
    pub fn stats(&self) -> ReceiveStats {
        self.stats
    }

    /// Take in one codeword's information bytes. Returns the file it
    /// finished, if any. Fill is ignored.
    ///
    /// # Errors
    ///
    /// If the packet fails its checks.
    pub fn push(&mut self, unit: &[u8]) -> Result<Option<Completed>, PacketError> {
        let packet = match Packet::decode(unit) {
            Ok(packet) => packet,
            Err(PacketError::Fill) => return Ok(None),
            Err(e) => {
                self.stats.packets += 1;
                self.stats.rejected += 1;
                return Err(e);
            }
        };
        self.stats.packets += 1;
        let packet = match packet {
            Packet::Meta(segment) => {
                self.stats.meta += 1;
                let (evicted, done) = self.table.admit_meta(&segment);
                self.evicted(evicted);
                if let Some(done) = &done {
                    self.forget(done.file_id);
                }
                return Ok(done);
            }
            Packet::Data(packet) => packet,
        };
        match self.table.admit(&packet) {
            Admission::Decode { evicted } => self.evicted(evicted),
            Admission::Mismatch => {
                self.stats.rejected += 1;
                return Ok(None);
            }
            Admission::Finished | Admission::BlockDone => {
                self.stats.redundant += 1;
                return Ok(None);
            }
        }
        let id = packet.file_id;
        let block = packet.symbol.block;
        let decoder = self
            .decoders
            .entry((id, block))
            .or_insert_with(|| BlockDecoder::new(id, block, packet.k.into(), packet.payload.len()));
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

    fn evicted(&mut self, evicted: Option<u32>) {
        if let Some(old) = evicted {
            self.stats.evicted += 1;
            self.forget(old);
        }
    }

    fn forget(&mut self, file_id: u32) {
        let keys: Vec<(u32, u8)> = self
            .decoders
            .range((file_id, 0)..=(file_id, u8::MAX))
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
        Admission, Receiver, SendError, Sender, TransferTable, MAX_ACTIVE_TRANSFERS, META_INTERVAL,
    };
    use crate::fountain::{LayoutError, SymbolId};
    use crate::meta::{build, BuildOptions, Prepared, SignatureStatus, SigningKey};
    use crate::packet::{Packet, DATA_OVERHEAD};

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

    fn prepared(contents: &[u8], name: &str) -> Prepared {
        build(contents, name, "N0CALL", BuildOptions::default()).unwrap()
    }

    fn sender(contents: &[u8], name: &str, unit: usize) -> Sender {
        Sender::new(&prepared(contents, name), unit).unwrap()
    }

    fn data(packet: &[u8]) -> crate::packet::DataPacket<'_> {
        match Packet::decode(packet).unwrap() {
            Packet::Data(d) => d,
            Packet::Meta(_) => panic!("metadata"),
        }
    }

    #[test]
    fn packets_carry_their_fields() {
        let mut s = sender(&file(500, 1), "f.bin", DATA_OVERHEAD + 64);
        let mut bytes = Vec::new();
        s.data_packet(0, &mut bytes);
        assert_eq!(bytes.len(), s.unit_len());
        let packet = data(&bytes);
        assert_eq!(packet.symbol, SymbolId { block: 0, esi: 0 });
        assert_eq!(packet.payload.len(), 64);
        assert_eq!(usize::from(packet.k), s.layout().symbols());
        assert_eq!(packet.file_id, s.file_id());
        assert_eq!(
            Sender::new(&prepared(&[], "e"), 100).err(),
            Some(SendError::Layout(LayoutError::Empty))
        );
        assert_eq!(
            Sender::new(&prepared(&[1], "e"), DATA_OVERHEAD).err(),
            Some(SendError::Unit)
        );
    }

    #[test]
    fn the_send_order_repeats_the_metadata() {
        let mut s = sender(&file(20_000, 1), "f.bin", 48);
        let segments = s.meta_packets() as u64;
        assert!(segments >= 1);
        let total = s.units_for(100);
        let mut meta = 0;
        let mut last = None;
        for n in 0..total {
            let mut bytes = Vec::new();
            s.unit(n, &mut bytes);
            match Packet::decode(&bytes).unwrap() {
                Packet::Meta(m) => {
                    assert_eq!(u64::from(m.count), segments);
                    meta += 1;
                }
                Packet::Data(d) => {
                    let seq = u64::from(d.symbol.esi) * s.layout().blocks() as u64
                        + u64::from(d.symbol.block);
                    assert_eq!(seq, last.map_or(0, |l| l + 1));
                    last = Some(seq);
                }
            }
        }
        assert_eq!(last, Some(99));
        assert_eq!(meta, segments * 100u64.div_ceil(META_INTERVAL));
    }

    #[test]
    fn a_file_survives_lost_packets() {
        let contents = file(20_000, 2);
        let key = SigningKey::from_seed(&[3; 32]);
        let options = BuildOptions {
            compress: true,
            signing_key: Some(&key),
            type_hint: "application/octet-stream",
        };
        let p = build(&contents, "f.bin", "K1AMXT", options).unwrap();
        let mut sender = Sender::new(&p, 100).unwrap();
        assert!(sender.meta_packets() > 1);
        let total = sender.units_for(sender.packets_for(50));
        let mut receiver = Receiver::new();
        let mut done = None;
        let mut bytes = Vec::new();
        for n in 0..total {
            // Lose one packet in five, the first metadata copy among them.
            if n % 5 == 0 {
                continue;
            }
            bytes.clear();
            sender.unit(n, &mut bytes);
            if let Some(c) = receiver.push(&bytes).unwrap() {
                done = Some((n, c));
                break;
            }
        }
        let (n, completed) = done.expect("recovered");
        assert!(n < total);
        assert_eq!(completed.file_id, p.file_id);
        let got = completed.result.unwrap();
        assert_eq!(got.contents, contents);
        assert_eq!(got.station, "K1AMXT");
        assert_eq!(got.type_hint, "application/octet-stream");
        assert_eq!(got.signature, SignatureStatus::Valid(key.public_key()));
        // Late packets of a finished file are ignored.
        bytes.clear();
        sender.unit(n + 1, &mut bytes);
        assert_eq!(receiver.push(&bytes), Ok(None));
        // So is fill.
        assert_eq!(receiver.push(&[0; 100]), Ok(None));
        let stats = receiver.stats();
        assert_eq!(stats.useful, sender.layout().symbols() as u64);
    }

    #[test]
    fn data_before_metadata_waits_for_it() {
        let contents = file(3_000, 6);
        let mut s = sender(&contents, "late.bin", 120);
        let mut receiver = Receiver::new();
        let mut bytes = Vec::new();
        for n in 0..s.packets_for(10) {
            bytes.clear();
            s.data_packet(n, &mut bytes);
            assert_eq!(receiver.push(&bytes), Ok(None));
        }
        let mut done = None;
        for i in 0..s.meta_packets() {
            bytes.clear();
            s.meta_packet(i, &mut bytes);
            done = receiver.push(&bytes).unwrap();
        }
        let got = done.expect("finished").result.unwrap();
        assert_eq!(got.contents, contents);
        assert_eq!(got.name, "late.bin");
    }

    #[test]
    fn several_blocks_and_files_at_once() {
        // 300 KB in 100-byte symbols: three blocks.
        let big = file(300_000, 3);
        let small = file(3_000, 4);
        let mut a = sender(&big, "a.bin", DATA_OVERHEAD + 100);
        let mut b = sender(&small, "b.bin", DATA_OVERHEAD + 100);
        assert_eq!(a.layout().blocks(), 3);
        let mut receiver = Receiver::new();
        let mut done = Vec::new();
        let mut bytes = Vec::new();
        for n in 0..a.units_for(a.packets_for(20)) {
            for (s, skip) in [(&mut a, 7), (&mut b, 3)] {
                if n % skip == 1 {
                    continue;
                }
                bytes.clear();
                s.unit(n, &mut bytes);
                if let Some(c) = receiver.push(&bytes).unwrap() {
                    done.push(c);
                }
            }
        }
        assert_eq!(done.len(), 2);
        assert_eq!(done[0].file_id, b.file_id());
        assert_eq!(done[0].result.as_ref().unwrap().contents, small);
        assert_eq!(done[1].result.as_ref().unwrap().contents, big);
    }

    #[test]
    fn the_table_drops_the_quietest_file() {
        let mut table = TransferTable::new();
        let mut senders: Vec<Sender> = (0..=MAX_ACTIVE_TRANSFERS as u32)
            .map(|id| sender(&file(200, 2 * id + 1), "f.bin", 69))
            .collect();
        let mut bytes = Vec::new();
        for s in &mut senders[..MAX_ACTIVE_TRANSFERS] {
            bytes.clear();
            s.data_packet(0, &mut bytes);
            assert_eq!(
                table.admit(&data(&bytes)),
                Admission::Decode { evicted: None }
            );
        }
        // Hear from the first file again, so the second is the quietest.
        bytes.clear();
        senders[0].data_packet(1, &mut bytes);
        assert_eq!(
            table.admit(&data(&bytes)),
            Admission::Decode { evicted: None }
        );
        bytes.clear();
        senders[MAX_ACTIVE_TRANSFERS].data_packet(0, &mut bytes);
        assert_eq!(
            table.admit(&data(&bytes)),
            Admission::Decode {
                evicted: Some(senders[1].file_id())
            }
        );
        assert_eq!(table.active(), MAX_ACTIVE_TRANSFERS);
        // A packet that disagrees about the size is refused.
        bytes.clear();
        senders[0].data_packet(2, &mut bytes);
        let mut other = data(&bytes);
        other.total_size += 1;
        assert_eq!(table.admit(&other), Admission::Mismatch);
    }
}
