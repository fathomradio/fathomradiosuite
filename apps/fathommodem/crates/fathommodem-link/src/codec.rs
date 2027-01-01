// SPDX-License-Identifier: GPL-2.0-or-later

//! Messages to PHY frames and back.
//!
//! A frame carries `blocks` codewords of one mode, interleaved together,
//! one message per codeword. On the way in, a frame's soft values are
//! deinterleaved into codewords, and the codewords are decoded through a
//! [`CodewordDecoder`], which the threaded runtime can spread across
//! cores. [`LocalDecoder`] decodes on the caller's thread.
//!
//! The frame header's 8-bit sequence number tells the receiver where a
//! frame sits in a data burst: bits 7-4 are the burst number modulo 16,
//! bits 3-1 the frame's index in the burst, and bit 0 is set on the
//! burst's last frame. Control frames send 0.

use alloc::vec;
use alloc::vec::Vec;

use fathommodem_fec::{Decoder, Interleaver, LdpcCode};
use fathommodem_phy::{tx, FrameHeader, RxFrame};

use crate::mode::{ldpc, CodeId, Mode};

/// A frame ready for the PHY transmitter.
#[derive(Clone, Debug, PartialEq)]
pub struct TxFrame {
    /// The frame header.
    pub header: FrameHeader,
    /// Payload bits, [`FrameHeader::payload_bits`] of them.
    pub bits: Vec<bool>,
}

/// What an over carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverKind {
    /// Connect request.
    Connect,
    /// Connect accept.
    Accept,
    /// A data burst.
    Data {
        /// Burst number, modulo 16.
        burst: u8,
        /// Mode index.
        mode: u8,
        /// Whether this is a repeat of the previous burst.
        repeat: bool,
    },
    /// Acknowledgement.
    Ack,
    /// Disconnect request.
    Disconnect,
    /// Disconnect accept.
    DisconnectAccept,
    /// Hands the channel to the other station.
    Turn,
    /// Asks for the channel.
    Break,
    /// Only identifies, after a session that ended without it.
    Identify,
}

/// One transmission: frames sent back to back.
#[derive(Clone, Debug, PartialEq)]
pub struct Transmission {
    /// What the over carries.
    pub kind: OverKind,
    /// The frames, in order.
    pub frames: Vec<TxFrame>,
    /// Whether the over includes a station identification.
    pub identifies: bool,
}

impl Transmission {
    /// Audio samples of the whole over.
    #[must_use]
    pub fn samples(&self) -> usize {
        self.frames.iter().map(|f| tx::frame_len(&f.header)).sum()
    }

    /// Air time of the whole over, in milliseconds, rounded up.
    #[must_use]
    pub fn duration_ms(&self) -> u64 {
        (self.samples() as u64 * 1000).div_ceil(u64::from(fathommodem_phy::AUDIO_RATE))
    }
}

/// Decodes batches of codewords of one code.
pub trait CodewordDecoder {
    /// Decode `ok.len()` codewords of `code` whose soft values lie one
    /// after another in `llrs`. Write each one's information bytes to
    /// its share of `info`, and whether it converged to `ok`. The output
    /// must not depend on how the work is split.
    fn decode(&mut self, code: &LdpcCode, llrs: &[f32], info: &mut [u8], ok: &mut [bool]);
}

/// Decodes on the caller's thread.
#[derive(Clone, Debug)]
pub struct LocalDecoder {
    max_iterations: u32,
    decoders: Vec<Decoder>,
}

impl LocalDecoder {
    /// A decoder that runs at most `max_iterations` per codeword.
    #[must_use]
    pub fn new(max_iterations: u32) -> Self {
        Self {
            max_iterations,
            decoders: Vec::new(),
        }
    }
}

impl CodewordDecoder for LocalDecoder {
    fn decode(&mut self, code: &LdpcCode, llrs: &[f32], info: &mut [u8], ok: &mut [bool]) {
        let i = match self.decoders.iter().position(|d| d.code() == code) {
            Some(i) => i,
            None => {
                self.decoders
                    .push(Decoder::new(code).with_max_iterations(self.max_iterations));
                self.decoders.len() - 1
            }
        };
        let decoder = &mut self.decoders[i];
        let n = code.codeword_bits();
        let k = code.info_bytes();
        for ((word, out), ok) in llrs.chunks_exact(n).zip(info.chunks_exact_mut(k)).zip(ok) {
            *ok = decoder
                .decode(word, out)
                .is_ok_and(|result| result.converged);
        }
    }
}

/// Codes and interleavers, built once and kept.
#[derive(Clone, Debug, Default)]
pub(crate) struct Codes {
    codes: Vec<(CodeId, LdpcCode)>,
    interleavers: Vec<((usize, usize), Interleaver)>,
}

impl Codes {
    pub fn code(&mut self, id: CodeId) -> &LdpcCode {
        let i = match self.codes.iter().position(|(c, _)| *c == id) {
            Some(i) => i,
            None => {
                self.codes.push((id, ldpc(id)));
                self.codes.len() - 1
            }
        };
        &self.codes[i].1
    }

    pub fn interleaver(&mut self, n: usize, depth: usize) -> &Interleaver {
        let i = match self.interleavers.iter().position(|(k, _)| *k == (n, depth)) {
            Some(i) => i,
            None => {
                let il = Interleaver::new(n, depth).expect("nonzero sizes");
                self.interleavers.push(((n, depth), il));
                self.interleavers.len() - 1
            }
        };
        &self.interleavers[i].1
    }

    /// Build one frame of `mode` with `blocks` codewords from the
    /// information bytes in `infos`. Each codeword carries the extra
    /// parity of the mode's profile.
    pub fn encode_frame(
        &mut self,
        mode: &Mode,
        blocks: u8,
        sequence: u8,
        infos: &[&[u8]],
    ) -> TxFrame {
        debug_assert_eq!(infos.len(), usize::from(blocks));
        let code = self.code(mode.code()).clone();
        let n = code.codeword_bits();
        let mut word = vec![0u8; code.codeword_bytes()];
        let mut coded = Vec::with_capacity(n * infos.len());
        for info in infos {
            code.encode(info, &mut word).expect("information length");
            coded.extend(
                word.iter()
                    .flat_map(|&b| (0..8).rev().map(move |i| (b >> i) & 1 == 1)),
            );
        }
        let mut bits = vec![false; coded.len()];
        self.interleaver(n, infos.len())
            .interleave(&coded, &mut bits)
            .expect("frame length");
        let mut header = mode.header(sequence);
        header.blocks = blocks;
        TxFrame { header, bits }
    }

    /// The code of the codewords of a first transmission in a frame
    /// with `header`, with the extra parity its profile sends.
    pub fn frame_code(header: &FrameHeader) -> Option<CodeId> {
        let extra = (header.slot_bits() / header.block_size.codeword_bits()) - 1;
        Some((header.rate?, header.block_size, extra))
    }

    /// Soft values of each codeword of `frame`, one after another.
    pub fn deinterleave(&mut self, frame: &RxFrame) -> Option<Vec<f32>> {
        let id = Self::frame_code(&frame.header)?;
        let n = self.code(id).codeword_bits();
        let depth = usize::from(frame.header.blocks);
        if frame.llrs.len() != n * depth {
            return None;
        }
        let mut out = vec![0.0; frame.llrs.len()];
        self.interleaver(n, depth)
            .deinterleave(&frame.llrs, &mut out)
            .ok()?;
        Some(out)
    }
}

/// Sequence number of frame `index` of burst `burst`.
#[must_use]
pub fn data_sequence(burst: u8, index: usize, last: bool) -> u8 {
    ((burst & 15) << 4) | ((index as u8 & 7) << 1) | u8::from(last)
}

/// Burst number, frame index and last-frame flag of a data frame.
#[must_use]
pub fn split_sequence(sequence: u8) -> (u8, usize, bool) {
    (
        sequence >> 4,
        usize::from((sequence >> 1) & 7),
        sequence & 1 == 1,
    )
}

#[cfg(test)]
mod tests {
    use super::{data_sequence, split_sequence};

    #[test]
    fn sequence_numbers_round_trip() {
        for burst in 0..16 {
            for index in 0..8 {
                for last in [false, true] {
                    let s = data_sequence(burst, index, last);
                    assert_eq!(split_sequence(s), (burst, index, last));
                }
            }
        }
    }
}
