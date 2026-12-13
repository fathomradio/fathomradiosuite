// SPDX-License-Identifier: GPL-2.0-or-later

//! Broadcast transfers on the air.
//!
//! A broadcast goes out as fountain-coded packets, one packet in the
//! information bytes of each LDPC codeword, in PHY frames of a
//! [`BroadcastFormat`]. Each format uses a modulation, code rate and
//! codeword length that no connected-session frame uses, so a receiver
//! tells broadcast frames from session frames by their header alone and
//! never decodes a frame twice.
//!
//! A long broadcast is cut into overs of at most [`MAX_OVER_FRAMES`]
//! frames, so other stations get the channel between them. Every over
//! after the first starts again with the transfer's first source
//! packets, which carry the sending station's callsign as plain ASCII,
//! so each over identifies the station.

use std::collections::BTreeMap;

use thalweg_broadcast::fountain::LayoutError;
use thalweg_broadcast::units::{self, Deframer};
use thalweg_broadcast::{
    build, BuildOptions, Completed, DataError, Receiver, Sender, SigningKey, HEADER_LEN,
};
use thalweg_fec::{BlockSize, Interleaver, LdpcCode, Rate};
use thalweg_link::{CodewordDecoder, TxFrame};
use thalweg_phy::{FrameHeader, Modulation, Profile, RxFrame};

/// Codewords in each broadcast frame, at most.
pub const BLOCKS_PER_FRAME: usize = 4;

/// Frames in one broadcast over, at most.
pub const MAX_OVER_FRAMES: usize = 8;

/// Frame format of broadcast packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BroadcastFormat {
    /// BPSK, rate 1/2, 2304-bit codewords: 144-byte packets.
    Robust,
    /// QPSK, rate 1/2, 1536-bit codewords: 96-byte packets.
    Fast,
}

impl BroadcastFormat {
    /// Every format.
    pub const ALL: [Self; 2] = [Self::Robust, Self::Fast];

    /// Payload modulation.
    #[must_use]
    pub fn modulation(self) -> Modulation {
        match self {
            Self::Robust => Modulation::Bpsk,
            Self::Fast => Modulation::Qpsk,
        }
    }

    /// LDPC code rate.
    #[must_use]
    pub fn rate(self) -> Rate {
        Rate::R1_2
    }

    /// Codeword length.
    #[must_use]
    pub fn block_size(self) -> BlockSize {
        match self {
            Self::Robust => BlockSize::Long,
            Self::Fast => BlockSize::Medium,
        }
    }

    /// Information bytes per codeword, which is the packet length.
    #[must_use]
    pub fn info_bytes(self) -> usize {
        let (num, den) = self.rate().fraction();
        self.block_size().codeword_bits() * num as usize / den as usize / 8
    }

    /// Fountain symbol bytes in each packet.
    #[must_use]
    pub fn symbol_size(self) -> usize {
        self.info_bytes() - HEADER_LEN
    }

    /// The format of a frame with `header`, if it is a broadcast frame.
    #[must_use]
    pub fn of(header: &FrameHeader) -> Option<Self> {
        Self::ALL.into_iter().find(|f| {
            header.modulation == f.modulation()
                && header.rate == Some(f.rate())
                && header.block_size == f.block_size()
        })
    }

    fn index(self) -> usize {
        match self {
            Self::Robust => 0,
            Self::Fast => 1,
        }
    }
}

/// LDPC codes and interleavers, built once and kept.
#[derive(Clone, Debug, Default)]
pub struct FrameCodes {
    codes: BTreeMap<usize, LdpcCode>,
    interleavers: BTreeMap<(usize, usize), Interleaver>,
}

impl FrameCodes {
    /// No codes built yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn code(&mut self, format: BroadcastFormat) -> &LdpcCode {
        self.codes
            .entry(format.index())
            .or_insert_with(|| LdpcCode::new(format.rate(), format.block_size()))
    }

    fn interleaver(&mut self, n: usize, depth: usize) -> &Interleaver {
        self.interleavers
            .entry((n, depth))
            .or_insert_with(|| Interleaver::new(n, depth).expect("nonzero sizes"))
    }

    /// One frame of `format` holding `units`, each [`BroadcastFormat::info_bytes`]
    /// long, one per codeword.
    fn encode_frame(
        &mut self,
        profile: &Profile,
        format: BroadcastFormat,
        sequence: u8,
        units: &[u8],
    ) -> TxFrame {
        let code = self.code(format).clone();
        let k = code.info_bytes();
        let n = code.codeword_bits();
        let blocks = units.len() / k;
        let mut word = vec![0u8; code.codeword_bytes()];
        let mut coded = Vec::with_capacity(n * blocks);
        for info in units.chunks_exact(k) {
            code.encode(info, &mut word).expect("information length");
            coded.extend(
                word.iter()
                    .flat_map(|&b| (0..8).rev().map(move |i| (b >> i) & 1 == 1)),
            );
        }
        let mut bits = vec![false; coded.len()];
        self.interleaver(n, blocks)
            .interleave(&coded, &mut bits)
            .expect("frame length");
        let header = FrameHeader {
            profile: profile.id,
            modulation: format.modulation(),
            rate: Some(format.rate()),
            block_size: format.block_size(),
            blocks: blocks as u8,
            sequence,
        };
        TxFrame { header, bits }
    }
}

/// Why a broadcast could not be prepared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BroadcastError {
    /// The name, station or contents are not valid.
    Data(DataError),
    /// The transfer does not fit the fountain code.
    Layout(LayoutError),
}

impl std::fmt::Display for BroadcastError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Data(e) => e.fmt(f),
            Self::Layout(e) => write!(f, "{e:?}"),
        }
    }
}

impl std::error::Error for BroadcastError {}

/// What to send and how.
#[derive(Clone, Copy, Debug)]
pub struct BroadcastRequest<'a> {
    /// Transfer identifier, unique among the transfers receivers may
    /// still remember.
    pub transfer_id: u32,
    /// The file.
    pub contents: &'a [u8],
    /// Its name.
    pub name: &'a str,
    /// Sending station's callsign.
    pub station: &'a str,
    /// Compress with zstd when that makes it smaller.
    pub compress: bool,
    /// Sign with this key.
    pub signing_key: Option<&'a SigningKey>,
    /// Frame format.
    pub format: BroadcastFormat,
    /// Repair packets beyond the source packets, in percent.
    pub repair_percent: u32,
}

/// A broadcast being sent, over by over.
#[derive(Clone, Debug)]
pub struct OutgoingBroadcast {
    sender: Sender,
    format: BroadcastFormat,
    next: u64,
    total: u64,
    /// Leading packets of block 0 that hold the station's callsign.
    id_symbols: u64,
    overs: u64,
    sequence: u8,
}

impl OutgoingBroadcast {
    /// Prepare `request`.
    ///
    /// # Errors
    ///
    /// If the name, station or contents are not valid, or too large.
    pub fn new(request: &BroadcastRequest<'_>) -> Result<Self, BroadcastError> {
        let (data, flags) = build(
            request.contents,
            request.name,
            request.station,
            BuildOptions {
                compress: request.compress,
                signing_key: request.signing_key,
            },
        )
        .map_err(BroadcastError::Data)?;
        let t = request.format.symbol_size();
        let sender =
            Sender::new(request.transfer_id, &data, flags, t).map_err(BroadcastError::Layout)?;
        // The transfer data starts with 14 bytes of fixed fields, then
        // the name and the station, each after a length byte.
        let id_end = 14 + 1 + request.name.len() + 1 + request.station.len();
        let id_symbols = id_end.div_ceil(t).min(sender.layout().block_symbols(0)) as u64;
        let total = sender.packets_for(request.repair_percent);
        Ok(Self {
            sender,
            format: request.format,
            next: 0,
            total,
            id_symbols,
            overs: 0,
            sequence: 0,
        })
    }

    /// Packets the whole broadcast sends, apart from the repeated
    /// identification packets.
    #[must_use]
    pub fn packets(&self) -> u64 {
        self.total
    }

    /// The transfer's identifier.
    #[must_use]
    pub fn transfer_id(&self) -> u32 {
        self.sender.transfer_id()
    }

    /// Whether every over has been taken.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.next >= self.total
    }

    /// The frames of the next over.
    pub fn next_over(&mut self, profile: &Profile, codes: &mut FrameCodes) -> Vec<TxFrame> {
        let unit = self.format.info_bytes();
        let per_packet = units::units_for(self.sender.packet_len(), unit);
        let budget = MAX_OVER_FRAMES * BLOCKS_PER_FRAME;
        let mut stream = Vec::new();
        let mut packet = Vec::new();
        if self.overs > 0 {
            let blocks = self.sender.layout().blocks() as u64;
            for esi in 0..self.id_symbols {
                packet.clear();
                self.sender.packet(esi * blocks, &mut packet);
                units::push_packet(&packet, unit, &mut stream);
            }
        }
        while self.next < self.total && stream.len() / unit + per_packet <= budget {
            packet.clear();
            self.sender.packet(self.next, &mut packet);
            units::push_packet(&packet, unit, &mut stream);
            self.next += 1;
        }
        self.overs += 1;
        stream
            .chunks(unit * BLOCKS_PER_FRAME)
            .map(|chunk| {
                let frame = codes.encode_frame(profile, self.format, self.sequence, chunk);
                self.sequence = self.sequence.wrapping_add(1);
                frame
            })
            .collect()
    }
}

/// Counts from a [`BroadcastReceiver`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BroadcastRxStats {
    /// Broadcast frames taken in.
    pub frames: u64,
    /// Codewords in them.
    pub codewords: u64,
    /// Codewords that did not decode.
    pub failed: u64,
    /// Packets passed to the fountain decoder.
    pub packets: u64,
    /// Transfers finished, readable or not.
    pub transfers: u64,
}

/// Receives broadcasts from PHY frames.
#[derive(Clone, Debug)]
pub struct BroadcastReceiver {
    codes: FrameCodes,
    deframers: [Deframer; 2],
    receiver: Receiver,
    stats: BroadcastRxStats,
}

impl Default for BroadcastReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl BroadcastReceiver {
    /// A receiver with no transfers under way.
    #[must_use]
    pub fn new() -> Self {
        Self {
            codes: FrameCodes::new(),
            deframers: BroadcastFormat::ALL.map(|f| Deframer::new(f.info_bytes())),
            receiver: Receiver::new(),
            stats: BroadcastRxStats::default(),
        }
    }

    /// Counts so far.
    #[must_use]
    pub fn stats(&self) -> BroadcastRxStats {
        self.stats
    }

    /// Take in `frame` if it is a broadcast frame, decoding it through
    /// `decoder`, and append the transfers it finishes to `out`.
    /// Returns whether it was a broadcast frame.
    pub fn push(
        &mut self,
        frame: &RxFrame,
        decoder: &mut dyn CodewordDecoder,
        out: &mut Vec<Completed>,
    ) -> bool {
        let Some(format) = BroadcastFormat::of(&frame.header) else {
            return false;
        };
        self.stats.frames += 1;
        let code = self.codes.code(format).clone();
        let n = code.codeword_bits();
        let k = code.info_bytes();
        let blocks = usize::from(frame.header.blocks);
        if frame.llrs.len() != n * blocks {
            return true;
        }
        let mut llrs = vec![0.0f32; frame.llrs.len()];
        if self
            .codes
            .interleaver(n, blocks)
            .deinterleave(&frame.llrs, &mut llrs)
            .is_err()
        {
            return true;
        }
        let mut info = vec![0u8; blocks * k];
        let mut ok = vec![false; blocks];
        decoder.decode(&code, &llrs, &mut info, &mut ok);
        let mut packet = Vec::new();
        for (unit, &good) in info.chunks_exact(k).zip(&ok) {
            self.stats.codewords += 1;
            if !good {
                self.stats.failed += 1;
            }
            packet.clear();
            if self.deframers[format.index()].push(unit, good, &mut packet) {
                self.stats.packets += 1;
                if let Ok(Some(done)) = self.receiver.push(&packet) {
                    self.stats.transfers += 1;
                    out.push(done);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BroadcastFormat, BroadcastReceiver, BroadcastRequest, FrameCodes, OutgoingBroadcast,
        BLOCKS_PER_FRAME, MAX_OVER_FRAMES,
    };
    use thalweg_link::LocalDecoder;
    use thalweg_phy::{Profile, RxFrame};

    /// What a perfect receiver would hand on for `frame`.
    fn perfect(frame: &thalweg_link::TxFrame) -> RxFrame {
        RxFrame {
            header: frame.header,
            llrs: frame
                .bits
                .iter()
                .map(|&b| if b { -8.0 } else { 8.0 })
                .collect(),
            position: 0,
            offset_hz: 0.0,
            end_offset_hz: 0.0,
            snr_db: 30.0,
        }
    }

    fn contents(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 37 % 251) as u8).collect()
    }

    #[test]
    fn formats_are_not_session_formats() {
        let profile = Profile::WIDE_2300;
        for mode in thalweg_link::MODES.iter().chain([&thalweg_link::CONTROL]) {
            assert_eq!(BroadcastFormat::of(&mode.header(&profile, 0)), None);
        }
        assert_eq!(BroadcastFormat::Robust.info_bytes(), 144);
        assert_eq!(BroadcastFormat::Fast.info_bytes(), 96);
    }

    #[test]
    fn a_file_goes_out_over_by_over_and_comes_back() {
        let profile = Profile::WIDE_2300;
        for format in BroadcastFormat::ALL {
            let file = contents(9000);
            let mut tx = OutgoingBroadcast::new(&BroadcastRequest {
                transfer_id: 77,
                contents: &file,
                name: "notes.bin",
                station: "N0CALL",
                compress: false,
                signing_key: None,
                format,
                repair_percent: 30,
            })
            .unwrap();
            let mut codes = FrameCodes::new();
            let mut rx = BroadcastReceiver::new();
            let mut decoder = LocalDecoder::new(20);
            let mut done = Vec::new();
            let mut overs = 0;
            let mut lost = 0;
            while !tx.is_done() {
                let frames = tx.next_over(&profile, &mut codes);
                assert!(frames.len() <= MAX_OVER_FRAMES);
                overs += 1;
                for (i, frame) in frames.iter().enumerate() {
                    assert!(usize::from(frame.header.blocks) <= BLOCKS_PER_FRAME);
                    // Lose one frame in five.
                    lost += 1;
                    if lost % 5 == 0 && i > 0 {
                        continue;
                    }
                    assert!(rx.push(&perfect(frame), &mut decoder, &mut done));
                }
            }
            assert!(overs > 1);
            assert_eq!(done.len(), 1, "{format:?}");
            let got = done[0].result.as_ref().unwrap();
            assert_eq!(got.contents, file);
            assert_eq!(got.station, "N0CALL");
            assert_eq!(got.name, "notes.bin");
        }
    }

    #[test]
    fn later_overs_start_with_the_callsign() {
        let profile = Profile::WIDE_2300;
        let file = contents(20_000);
        let mut tx = OutgoingBroadcast::new(&BroadcastRequest {
            transfer_id: 5,
            contents: &file,
            name: "a.bin",
            station: "K1AMXT",
            compress: false,
            signing_key: None,
            format: BroadcastFormat::Robust,
            repair_percent: 10,
        })
        .unwrap();
        let mut codes = FrameCodes::new();
        let first = tx.next_over(&profile, &mut codes);
        let second = tx.next_over(&profile, &mut codes);
        // The first codeword of each over is the same packet.
        let n = 2304;
        let lead = |frames: &[thalweg_link::TxFrame]| {
            let blocks = usize::from(frames[0].header.blocks);
            let il = thalweg_fec::Interleaver::new(n, blocks).unwrap();
            let mut words = vec![false; n * blocks];
            il.deinterleave(&frames[0].bits, &mut words).unwrap();
            words[..n].to_vec()
        };
        assert_eq!(lead(&first), lead(&second));
    }
}
