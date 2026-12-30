// SPDX-License-Identifier: GPL-2.0-or-later

//! How a resumable session's stream carries the hosts' data.
//!
//! In on-air version 4 each stream is a row of records. A record is two
//! bytes and then its contents: bit 15 says whether the contents are
//! compressed, bits 14 to 0 are their length. Compressed contents are one
//! raw DEFLATE stream (RFC 1951) that stands alone, so a session can be
//! resumed anywhere without keeping a history.
//!
//! The link counts the stream's bytes; hosts count their own data.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

/// Most of a host's data in one record.
pub const MAX_RECORD_DATA: usize = 4096;
/// Data that does not get smaller goes in records this long, so that it
/// reaches the other host sooner.
const PLAIN_RECORD: usize = 1024;
const COMPRESSED: u16 = 1 << 15;
/// Bytes before a record's contents.
const HEADER: usize = 2;
/// DEFLATE effort, 0 to 10.
const LEVEL: u8 = 9;

/// Where the records of a stream not yet confirmed end.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Records {
    /// End of each record in the stream, and in the host's data.
    ends: VecDeque<(u32, u64)>,
    /// The host's data in the records confirmed whole.
    done: u64,
}

impl Records {
    /// Records that end at `ends`, after `done` bytes of data. `None` if
    /// they do not cover the stream from `start` to `end` in order.
    pub fn new(ends: VecDeque<(u32, u64)>, done: u64, start: u32, end: u32) -> Option<Self> {
        let mut last = (start, done);
        for &(wire, data) in &ends {
            if wire <= last.0 || data <= last.1 || data - last.1 > MAX_RECORD_DATA as u64 {
                return None;
            }
            last = (wire, data);
        }
        (last.0 == end).then_some(Self { ends, done })
    }

    pub fn ends(&self) -> &VecDeque<(u32, u64)> {
        &self.ends
    }

    /// The host's data confirmed so far, in whole records.
    pub fn done(&self) -> u64 {
        self.done
    }

    /// The host's data so far, confirmed and waiting.
    pub fn end(&self) -> u64 {
        self.ends.back().map_or(self.done, |&(_, data)| data)
    }

    /// The host's data not yet confirmed.
    pub fn waiting(&self) -> usize {
        (self.end() - self.done) as usize
    }

    /// Add `data` as records to `stream`, which ends at `end`.
    pub fn push(&mut self, data: &[u8], mut end: u32, stream: &mut Vec<u8>) {
        let mut add = |contents: &[u8], len: usize, flag: u16| {
            stream.extend_from_slice(&(contents.len() as u16 | flag).to_be_bytes());
            stream.extend_from_slice(contents);
            end += (HEADER + contents.len()) as u32;
            let data = self.end() + len as u64;
            self.ends.push_back((end, data));
        };
        for chunk in data.chunks(MAX_RECORD_DATA) {
            let small = compress_to_vec(chunk, LEVEL);
            if small.len() < chunk.len() {
                add(&small, chunk.len(), COMPRESSED);
            } else {
                for plain in chunk.chunks(PLAIN_RECORD) {
                    add(plain, plain.len(), 0);
                }
            }
        }
    }

    /// The other station has the stream up to `end`.
    pub fn confirm(&mut self, end: u32) {
        while let Some(&(wire, data)) = self.ends.front() {
            if wire > end {
                break;
            }
            self.done = data;
            self.ends.pop_front();
        }
    }
}

/// Takes the host's data back out of a stream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Unpacker {
    /// The start of a record whose end has not arrived.
    pub partial: Vec<u8>,
    /// The host's data passed on so far.
    pub total: u64,
}

/// A record this format does not allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BadRecord;

impl Unpacker {
    /// The data of every record that is whole with the next `bytes`.
    pub fn take(&mut self, bytes: &[u8]) -> Result<Vec<u8>, BadRecord> {
        self.partial.extend_from_slice(bytes);
        let mut data = Vec::new();
        let mut at = 0;
        while let Some(header) = self.partial[at..].first_chunk::<HEADER>() {
            let header = u16::from_be_bytes(*header);
            let len = usize::from(header & !COMPRESSED);
            if len == 0 || len > MAX_RECORD_DATA {
                return Err(BadRecord);
            }
            let start = at + HEADER;
            let Some(contents) = self.partial.get(start..start + len) else {
                break;
            };
            if header & COMPRESSED == 0 {
                data.extend_from_slice(contents);
            } else {
                let contents = decompress_to_vec_with_limit(contents, MAX_RECORD_DATA)
                    .map_err(|_| BadRecord)?;
                if contents.is_empty() {
                    return Err(BadRecord);
                }
                data.extend_from_slice(&contents);
            }
            at = start + len;
        }
        self.partial.drain(..at);
        self.total += data.len() as u64;
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::{BadRecord, Records, Unpacker, MAX_RECORD_DATA};
    use alloc::vec;
    use alloc::vec::Vec;

    fn noise(len: usize) -> Vec<u8> {
        let mut x = 1u32;
        (0..len)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn data_comes_back_however_the_stream_is_cut() {
        let text = "K1ABC 599 FN31 ".repeat(700);
        let writes = [text.as_bytes(), b"73", &noise(5_000), b"", &[0; 9_000]];
        let mut records = Records::default();
        let mut stream = Vec::new();
        for data in writes {
            let end = stream.len() as u32;
            records.push(data, end, &mut stream);
        }
        let whole = writes.concat();
        assert_eq!(records.waiting(), whole.len());
        assert!(stream.len() < whole.len() / 2);
        for cut in [1, 2, 7, 500, stream.len()] {
            let mut unpacker = Unpacker::default();
            let mut got = Vec::new();
            for part in stream.chunks(cut) {
                got.extend(unpacker.take(part).unwrap());
                // What is confirmed at the other end matches what it has.
                assert_eq!(unpacker.total, got.len() as u64);
            }
            assert!(got == whole, "cut every {cut}");
            assert!(unpacker.partial.is_empty());
        }
    }

    /// Test vectors from `docs/on-air-format-v4.md`.
    #[test]
    fn reads_the_documented_vectors() {
        let mut stream = Vec::new();
        Records::default().push(b"QTC 1 FN31", 0, &mut stream);
        assert_eq!(stream, b"\x00\nQTC 1 FN31");
        let compressed = [0x80, 0x07, 0x33, 0x37, 0x36, 0x1F, 0x06, 0x10, 0x00];
        let data = Unpacker::default().take(&compressed).unwrap();
        assert_eq!(data, "73".repeat(99).as_bytes());
    }

    #[test]
    fn data_that_does_not_shrink_costs_two_bytes_a_kilobyte() {
        let mut stream = Vec::new();
        Records::default().push(&noise(8_192), 0, &mut stream);
        assert_eq!(stream.len(), 8_192 + 8 * 2);
    }

    #[test]
    fn confirming_counts_whole_records() {
        let mut records = Records::default();
        let mut stream = Vec::new();
        records.push(&noise(1_500), 0, &mut stream);
        records.confirm(1_025);
        assert_eq!((records.done(), records.waiting()), (0, 1_500));
        records.confirm(1_026);
        assert_eq!((records.done(), records.waiting()), (1_024, 476));
        records.confirm(stream.len() as u32);
        assert_eq!((records.done(), records.waiting()), (1_500, 0));
        assert_eq!(records.end(), 1_500);
    }

    #[test]
    fn a_record_that_is_not_allowed_is_refused() {
        let bomb = miniz_oxide::deflate::compress_to_vec(&vec![0; MAX_RECORD_DATA + 1], 9);
        let mut long = (bomb.len() as u16 | 1 << 15).to_be_bytes().to_vec();
        long.extend(bomb);
        for bad in [
            &[0, 0][..],
            &[0x80, 0],
            &[0x10, 0x01],
            &[0x80, 1, 0xFF],
            &long,
        ] {
            assert_eq!(Unpacker::default().take(bad), Err(BadRecord), "{bad:?}");
        }
    }
}
