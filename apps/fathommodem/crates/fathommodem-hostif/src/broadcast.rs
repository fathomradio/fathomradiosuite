// SPDX-License-Identifier: GPL-2.0-or-later

//! Broadcasts and datagrams on the air.
//!
//! A broadcast goes out as packets, one in the information bytes of
//! each LDPC codeword, in broadcast frames of a [`BroadcastFormat`]. A
//! datagram goes out as one datagram frame of the same format, sent
//! more than once. The frame type in the header tells these frames
//! from session frames.
//!
//! A long broadcast is cut into overs of at most [`MAX_OVER_FRAMES`]
//! frames, so other stations get the channel between them. Every over
//! starts with the metadata packets, which carry the sending station's
//! callsign as plain ASCII, so each over identifies the station and a
//! station that tunes in late learns what the file is.

use std::collections::BTreeMap;

use fathommodem_broadcast::{
    build, BuildOptions, Completed, DataError, Receiver, SendError, Sender, SigningKey,
    META_INTERVAL,
};
use fathommodem_fec::{BlockSize, Interleaver, LdpcCode, Rate};
use fathommodem_link::{CodewordDecoder, Datagram, TxFrame, DATAGRAM_OVERHEAD};
use fathommodem_phy::tx::frame_len;
use fathommodem_phy::{FrameHeader, FrameType, Modulation, Profile, RxFrame};

/// Codewords in each broadcast frame, at most.
pub const BLOCKS_PER_FRAME: usize = 4;

/// Frames in one broadcast over, at most.
pub const MAX_OVER_FRAMES: usize = 8;

/// Largest datagram, in bytes: what one frame of four codewords holds
/// in the format with the shorter codewords.
pub const MAX_DATAGRAM: usize = BLOCKS_PER_FRAME * 96 - DATAGRAM_OVERHEAD;

/// Frame format of broadcast packets and datagrams.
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

    /// The format of a broadcast or datagram frame with `header`.
    #[must_use]
    pub fn of(header: &FrameHeader) -> Option<Self> {
        if header.redundancy != 0 {
            return None;
        }
        Self::ALL.into_iter().find(|f| {
            header.modulation == f.modulation()
                && header.rate == Some(f.rate())
                && header.block_size == f.block_size()
        })
    }

    /// Header of a frame of `blocks` codewords.
    fn header(
        self,
        profile: &Profile,
        frame_type: FrameType,
        sequence: u8,
        blocks: usize,
    ) -> FrameHeader {
        FrameHeader {
            version: fathommodem_phy::VERSION,
            frame_type,
            profile: profile.id,
            modulation: self.modulation(),
            rate: Some(self.rate()),
            block_size: self.block_size(),
            blocks: blocks as u8,
            sequence,
            redundancy: 0,
        }
    }

    /// Codewords that fit one over of at most `max_samples` of audio: full
    /// frames, then one shorter frame.
    #[must_use]
    pub fn over_blocks(self, profile: &Profile, max_samples: usize) -> usize {
        let len = |blocks| frame_len(&self.header(profile, FrameType::Broadcast, 0, blocks));
        let full = (max_samples / len(BLOCKS_PER_FRAME)).min(MAX_OVER_FRAMES);
        if full == MAX_OVER_FRAMES {
            return full * BLOCKS_PER_FRAME;
        }
        let left = max_samples - full * len(BLOCKS_PER_FRAME);
        let rest = (1..BLOCKS_PER_FRAME).rev().find(|&n| len(n) <= left);
        full * BLOCKS_PER_FRAME + rest.unwrap_or(0)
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

    /// One frame of `format` and `frame_type` holding `units`, each
    /// [`BroadcastFormat::info_bytes`] long, one per codeword.
    fn encode_frame(
        &mut self,
        profile: &Profile,
        format: BroadcastFormat,
        frame_type: FrameType,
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
        let header = format.header(profile, frame_type, sequence, blocks);
        TxFrame { header, bits }
    }

    /// Decode every codeword of `frame` through `decoder`. Returns the
    /// information bytes, one codeword after another, and whether each
    /// codeword decoded, or `None` if the frame is not of a format.
    fn decode_frame(
        &mut self,
        frame: &RxFrame,
        decoder: &mut dyn CodewordDecoder,
    ) -> Option<(Vec<u8>, Vec<bool>)> {
        let format = BroadcastFormat::of(&frame.header)?;
        let code = self.code(format).clone();
        let n = code.codeword_bits();
        let blocks = usize::from(frame.header.blocks);
        if frame.llrs.len() != n * blocks {
            return None;
        }
        let mut llrs = vec![0.0f32; frame.llrs.len()];
        self.interleaver(n, blocks)
            .deinterleave(&frame.llrs, &mut llrs)
            .ok()?;
        let mut info = vec![0u8; blocks * code.info_bytes()];
        let mut ok = vec![false; blocks];
        decoder.decode(&code, &llrs, &mut info, &mut ok);
        Some((info, ok))
    }
}

/// Why a broadcast or datagram could not be prepared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BroadcastError {
    /// The name, station or contents are not valid.
    Data(DataError),
    /// The file does not fit the fountain code.
    Send(SendError),
    /// The datagram does not fit one frame.
    TooLong,
    /// One over would be longer than allowed.
    OverLimit,
}

impl std::fmt::Display for BroadcastError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Data(e) => e.fmt(f),
            Self::Send(e) => write!(f, "{e:?}"),
            Self::TooLong => f.write_str("datagram too long"),
            Self::OverLimit => f.write_str("does not fit the transmit time limit"),
        }
    }
}

impl std::error::Error for BroadcastError {}

/// What to send and how.
#[derive(Clone, Copy, Debug)]
pub struct BroadcastRequest<'a> {
    /// The file.
    pub contents: &'a [u8],
    /// Its name.
    pub name: &'a str,
    /// Sending station's callsign.
    pub station: &'a str,
    /// Type hint, such as a MIME type. May be empty.
    pub type_hint: &'a str,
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
    /// Whether the metadata, with the callsign, went out after the last
    /// data packet.
    closed: bool,
    sequence: u8,
    size: u64,
}

impl OutgoingBroadcast {
    /// Prepare `request`.
    ///
    /// # Errors
    ///
    /// If the name, station or contents are not valid, or too large.
    pub fn new(request: &BroadcastRequest<'_>) -> Result<Self, BroadcastError> {
        let prepared = build(
            request.contents,
            request.name,
            request.station,
            BuildOptions {
                compress: request.compress,
                signing_key: request.signing_key,
                type_hint: request.type_hint,
            },
        )
        .map_err(BroadcastError::Data)?;
        let sender =
            Sender::new(&prepared, request.format.info_bytes()).map_err(BroadcastError::Send)?;
        let total = sender.packets_for(request.repair_percent);
        Ok(Self {
            sender,
            format: request.format,
            next: 0,
            total,
            closed: false,
            sequence: 0,
            size: request.contents.len() as u64,
        })
    }

    /// Data packets the whole broadcast sends, apart from the metadata.
    #[must_use]
    pub fn packets(&self) -> u64 {
        self.total
    }

    /// The file ID.
    #[must_use]
    pub fn file_id(&self) -> u32 {
        self.sender.file_id()
    }

    /// Bytes in the file, before any compression.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Progress as bytes of the file: the share of the planned data
    /// packets taken so far, applied to [`size`](Self::size). It reaches
    /// the size when the last over is taken. Repair packets count, so this
    /// says how far sending has got, not what any receiver holds.
    #[must_use]
    pub fn bytes_sent(&self) -> u64 {
        if self.total == 0 {
            return self.size;
        }
        (u128::from(self.size) * u128::from(self.next.min(self.total)) / u128::from(self.total))
            as u64
    }

    /// Whether every over has been taken.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.next >= self.total && self.closed
    }

    /// Whether an over of at most `max_samples` of audio holds the metadata
    /// and at least one data packet.
    #[must_use]
    pub fn fits(&self, profile: &Profile, max_samples: usize) -> bool {
        self.format.over_blocks(profile, max_samples) > self.sender.meta_packets()
    }

    /// The frames of the next over: the metadata, then data packets,
    /// with the metadata again after every [`META_INTERVAL`] of them and
    /// after the last, so that the broadcast ends with the callsign. Where
    /// it does not fit there, it makes an over of its own. The
    /// over is at most `max_samples` of audio when the broadcast
    /// [`fits`](Self::fits).
    pub fn next_over(
        &mut self,
        profile: &Profile,
        max_samples: usize,
        codes: &mut FrameCodes,
    ) -> Vec<TxFrame> {
        let unit = self.format.info_bytes();
        let segments = self.sender.meta_packets();
        // Never less than the metadata and one packet, so it always ends.
        let budget = self
            .format
            .over_blocks(profile, max_samples)
            .max(segments + 1);
        let mut stream = Vec::with_capacity(budget * unit);
        let mut since_meta = META_INTERVAL;
        while self.next < self.total {
            let need = if since_meta == META_INTERVAL {
                segments + 1
            } else {
                1
            };
            if stream.len() / unit + need > budget {
                break;
            }
            if since_meta == META_INTERVAL {
                for i in 0..segments {
                    self.sender.meta_packet(i, &mut stream);
                }
                since_meta = 0;
            }
            self.sender.data_packet(self.next, &mut stream);
            self.next += 1;
            since_meta += 1;
        }
        if self.next >= self.total && stream.len() / unit + segments <= budget {
            for i in 0..segments {
                self.sender.meta_packet(i, &mut stream);
            }
            self.closed = true;
        }
        stream
            .chunks(unit * BLOCKS_PER_FRAME)
            .map(|chunk| {
                let frame = codes.encode_frame(
                    profile,
                    self.format,
                    FrameType::Broadcast,
                    self.sequence,
                    chunk,
                );
                self.sequence = self.sequence.wrapping_add(1);
                frame
            })
            .collect()
    }
}

/// The frames of an over that sends `datagram` `copies` times, in
/// `format`, or as many times as fit `max_samples` of audio.
///
/// # Errors
///
/// [`BroadcastError::TooLong`] if the datagram does not fit one frame
/// of [`BLOCKS_PER_FRAME`] codewords, and [`BroadcastError::OverLimit`] if
/// that frame is longer than `max_samples`.
pub fn datagram_over(
    datagram: &Datagram,
    format: BroadcastFormat,
    copies: usize,
    profile: &Profile,
    max_samples: usize,
    codes: &mut FrameCodes,
) -> Result<Vec<TxFrame>, BroadcastError> {
    let unit = format.info_bytes();
    let blocks = datagram.encoded_len().div_ceil(unit);
    if blocks > BLOCKS_PER_FRAME {
        return Err(BroadcastError::TooLong);
    }
    let mut bytes = vec![0u8; blocks * unit];
    if !datagram.encode(&mut bytes) {
        return Err(BroadcastError::TooLong);
    }
    let frame = codes.encode_frame(profile, format, FrameType::Datagram, 0, &bytes);
    let fit = max_samples / frame_len(&frame.header);
    if fit == 0 {
        return Err(BroadcastError::OverLimit);
    }
    Ok(vec![frame; copies.clamp(1, fit)])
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
    /// Files finished, readable or not.
    pub transfers: u64,
    /// Datagram frames taken in.
    pub datagram_frames: u64,
    /// Datagrams read whole.
    pub datagrams: u64,
}

/// Receives broadcasts and datagrams from PHY frames.
#[derive(Clone, Debug, Default)]
pub struct BroadcastReceiver {
    codes: FrameCodes,
    receiver: Receiver,
    stats: BroadcastRxStats,
}

impl BroadcastReceiver {
    /// A receiver with no files under way.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts so far.
    #[must_use]
    pub fn stats(&self) -> BroadcastRxStats {
        self.stats
    }

    /// Take in `frame` if it is a broadcast frame, decoding it through
    /// `decoder`, and append the files it finishes to `out`. Returns
    /// whether it was a broadcast frame.
    pub fn push(
        &mut self,
        frame: &RxFrame,
        decoder: &mut dyn CodewordDecoder,
        out: &mut Vec<Completed>,
    ) -> bool {
        if frame.header.frame_type != FrameType::Broadcast {
            return false;
        }
        self.stats.frames += 1;
        let Some((info, ok)) = self.codes.decode_frame(frame, decoder) else {
            return true;
        };
        let k = info.len() / ok.len();
        for (unit, &good) in info.chunks_exact(k).zip(&ok) {
            self.stats.codewords += 1;
            if !good {
                self.stats.failed += 1;
                continue;
            }
            self.stats.packets += 1;
            if let Ok(Some(done)) = self.receiver.push(unit) {
                self.stats.transfers += 1;
                out.push(done);
            }
        }
        true
    }

    /// Save the packets heard of unfinished broadcasts; see
    /// [`fathommodem_broadcast::Receiver::checkpoint`].
    #[must_use]
    pub fn checkpoint(&self) -> Vec<u8> {
        self.receiver.checkpoint()
    }

    /// Feed a [`checkpoint`](Self::checkpoint) back in and append the files
    /// it finishes to `out`. A damaged checkpoint changes nothing.
    ///
    /// # Errors
    ///
    /// If the checkpoint is not one, is damaged, or holds a bad packet.
    pub fn resume(
        &mut self,
        checkpoint: &[u8],
        out: &mut Vec<Completed>,
    ) -> Result<(), fathommodem_broadcast::CheckpointError> {
        let done = self.receiver.resume(checkpoint)?;
        self.stats.transfers += done.len() as u64;
        out.extend(done);
        Ok(())
    }

    /// Read the datagram in `frame` if it is a datagram frame, decoding
    /// it through `decoder`. Returns `None` for other frames, and
    /// `Some(None)` for a datagram frame that did not decode.
    pub fn datagram(
        &mut self,
        frame: &RxFrame,
        decoder: &mut dyn CodewordDecoder,
    ) -> Option<Option<Datagram>> {
        if frame.header.frame_type != FrameType::Datagram {
            return None;
        }
        self.stats.datagram_frames += 1;
        let Some((info, ok)) = self.codes.decode_frame(frame, decoder) else {
            return Some(None);
        };
        let datagram = ok
            .iter()
            .all(|&good| good)
            .then(|| Datagram::decode(&info))
            .flatten();
        self.stats.datagrams += u64::from(datagram.is_some());
        Some(datagram)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        datagram_over, BroadcastFormat, BroadcastReceiver, BroadcastRequest, FrameCodes,
        OutgoingBroadcast, BLOCKS_PER_FRAME, MAX_DATAGRAM, MAX_OVER_FRAMES,
    };
    use fathommodem_link::{Callsign, Datagram, LocalDecoder};
    use fathommodem_phy::tx::frame_len;
    use fathommodem_phy::{FrameType, Profile, RxFrame, AUDIO_RATE};

    /// What a perfect receiver would hand on for `frame`.
    fn perfect(frame: &fathommodem_link::TxFrame) -> RxFrame {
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
            clock_ppm: 0.0,
            snr_db: 30.0,
        }
    }

    fn contents(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 37 % 251) as u8).collect()
    }

    fn request(file: &[u8], format: BroadcastFormat) -> BroadcastRequest<'_> {
        BroadcastRequest {
            contents: file,
            name: "notes.bin",
            station: "N0CALL",
            type_hint: "",
            compress: false,
            signing_key: None,
            format,
            repair_percent: 30,
        }
    }

    #[test]
    fn formats_hold_whole_packets() {
        assert_eq!(BroadcastFormat::Robust.info_bytes(), 144);
        assert_eq!(BroadcastFormat::Fast.info_bytes(), 96);
    }

    #[test]
    fn a_file_goes_out_over_by_over_and_comes_back() {
        let profile = Profile::WIDE_2300;
        for format in BroadcastFormat::ALL {
            let file = contents(9000);
            let mut tx = OutgoingBroadcast::new(&request(&file, format)).unwrap();
            let mut codes = FrameCodes::new();
            let mut rx = BroadcastReceiver::new();
            let mut decoder = LocalDecoder::new(20);
            let mut done = Vec::new();
            let mut overs = 0;
            let mut lost = 0;
            while !tx.is_done() {
                let frames = tx.next_over(&profile, usize::MAX, &mut codes);
                assert!(frames.len() <= MAX_OVER_FRAMES);
                overs += 1;
                for frame in &frames {
                    assert_eq!(frame.header.frame_type, FrameType::Broadcast);
                    assert!(usize::from(frame.header.blocks) <= BLOCKS_PER_FRAME);
                    // Lose one frame in five, the first of an over too.
                    lost += 1;
                    if lost % 5 == 0 {
                        continue;
                    }
                    assert!(rx.push(&perfect(frame), &mut decoder, &mut done));
                }
            }
            assert!(overs > 1);
            assert_eq!(done.len(), 1, "{format:?}");
            assert_eq!(done[0].file_id, tx.file_id());
            let got = done[0].result.as_ref().unwrap();
            assert_eq!(got.contents, file);
            assert_eq!(got.station, "N0CALL");
            assert_eq!(got.name, "notes.bin");
        }
    }

    #[test]
    fn overs_keep_to_the_time_limit_on_every_profile() {
        let file = contents(4000);
        let mut codes = FrameCodes::new();
        for profile in [Profile::WIDE_2300, Profile::NARROW_500, Profile::WIDE_2800] {
            for format in BroadcastFormat::ALL {
                for limit_s in [15, 20, 42] {
                    let limit = limit_s * AUDIO_RATE as usize;
                    let mut tx = OutgoingBroadcast::new(&request(&file, format)).unwrap();
                    if !tx.fits(&profile, limit) {
                        // Only the slowest way to send needs longer.
                        assert_eq!(profile.id, Profile::NARROW_500.id);
                        assert_eq!((format, limit_s), (BroadcastFormat::Robust, 15));
                        continue;
                    }
                    let (mut blocks, mut longest) = (0, 0);
                    while !tx.is_done() {
                        let frames = tx.next_over(&profile, limit, &mut codes);
                        let len: usize = frames.iter().map(|f| frame_len(&f.header)).sum();
                        assert!(len <= limit, "{len} samples in {limit_s} s");
                        longest = longest.max(len);
                        blocks += frames
                            .iter()
                            .map(|f| usize::from(f.header.blocks))
                            .sum::<usize>();
                    }
                    assert!(blocks as u64 > tx.packets());
                    // The time allowed is used, to within one codeword.
                    let one = frame_len(&format.header(&profile, FrameType::Broadcast, 0, 1));
                    let whole = MAX_OVER_FRAMES
                        * frame_len(&format.header(&profile, FrameType::Broadcast, 0, 4));
                    if blocks > 32 {
                        assert!(longest + one > limit.min(whole), "{longest} of {limit}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_datagram_drops_copies_rather_than_overrun_the_limit() {
        let mut codes = FrameCodes::new();
        let d = Datagram {
            from: Callsign::new("N0CALL").unwrap(),
            to: None,
            port: 0,
            data: vec![7; MAX_DATAGRAM],
        };
        let mut copies = |limit_s: usize| {
            datagram_over(
                &d,
                BroadcastFormat::Robust,
                2,
                &Profile::WIDE_2300,
                limit_s * AUDIO_RATE as usize,
                &mut codes,
            )
            .map(|frames| frames.len())
        };
        // One copy takes about 5 s.
        assert_eq!(copies(20), Ok(2));
        assert_eq!(copies(8), Ok(1));
        assert_eq!(copies(3), Err(super::BroadcastError::OverLimit));
    }

    #[test]
    fn every_over_starts_with_the_callsign_and_the_last_ends_with_it() {
        let profile = Profile::WIDE_2300;
        let file = contents(20_000);
        let mut tx = OutgoingBroadcast::new(&request(&file, BroadcastFormat::Robust)).unwrap();
        let mut codes = FrameCodes::new();
        let first = tx.next_over(&profile, usize::MAX, &mut codes);
        let second = tx.next_over(&profile, usize::MAX, &mut codes);
        let n = 2304;
        let lead = |frames: &[fathommodem_link::TxFrame]| {
            let blocks = usize::from(frames[0].header.blocks);
            let il = fathommodem_fec::Interleaver::new(n, blocks).unwrap();
            let mut words = vec![false; n * blocks];
            il.deinterleave(&frames[0].bits, &mut words).unwrap();
            words[..n].to_vec()
        };
        // The first codeword of each over is the same metadata packet.
        assert_eq!(lead(&first), lead(&second));

        // So is one of the last frame, whether it shares an over with data
        // or has one of its own because the time was up.
        for limit in [usize::MAX, 30 * 8000, 20 * 8000, 15 * 8000] {
            let mut tx = OutgoingBroadcast::new(&request(&file, BroadcastFormat::Robust)).unwrap();
            let mut last = Vec::new();
            while !tx.is_done() {
                last = tx.next_over(&profile, limit, &mut codes);
            }
            let frame = last.last().unwrap();
            let blocks = usize::from(frame.header.blocks);
            let il = fathommodem_fec::Interleaver::new(n, blocks).unwrap();
            let mut words = vec![false; n * blocks];
            il.deinterleave(&frame.bits, &mut words).unwrap();
            let meta = lead(&first);
            assert!(words.chunks(n).any(|w| w == meta), "{limit}");
        }
    }

    #[test]
    fn a_datagram_fits_one_frame_of_either_format() {
        let profile = Profile::WIDE_2300;
        let mut codes = FrameCodes::new();
        let mut rx = BroadcastReceiver::new();
        let mut decoder = LocalDecoder::new(20);
        for format in BroadcastFormat::ALL {
            let d = Datagram {
                from: Callsign::new("N0CALL").unwrap(),
                to: None,
                port: 3,
                data: vec![0x41; MAX_DATAGRAM],
            };
            let frames = datagram_over(&d, format, 2, &profile, usize::MAX, &mut codes).unwrap();
            assert_eq!(frames.len(), 2);
            for frame in &frames {
                assert_eq!(frame.header.frame_type, FrameType::Datagram);
                let got = rx.datagram(&perfect(frame), &mut decoder);
                assert_eq!(got, Some(Some(d.clone())));
                let mut done = Vec::new();
                assert!(!rx.push(&perfect(frame), &mut decoder, &mut done));
            }
            let long = Datagram {
                data: vec![0; MAX_DATAGRAM + 1],
                ..d
            };
            let fits = datagram_over(&long, format, 1, &profile, usize::MAX, &mut codes).is_ok();
            assert_eq!(fits, format == BroadcastFormat::Robust);
        }
    }
}
