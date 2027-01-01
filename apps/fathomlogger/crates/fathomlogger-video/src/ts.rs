// SPDX-License-Identifier: GPL-2.0-or-later

//! An MPEG transport stream with one H.264 video and nothing else, written
//! from ISO/IEC 13818-1 (ITU-T H.222.0).

const PACKET: usize = 188;
const TABLE: u16 = 0x1000;
const VIDEO: u16 = 0x0100;
/// The clock runs this much behind the pictures, in 1/90,000 second, so that
/// a player has each one before it is due.
const AHEAD: u64 = 45_000;
/// 33 bits.
const WRAP: u64 = 1 << 33;

/// Counts the packets of each of the three parts.
#[derive(Default)]
pub struct Mux {
    programs: u8,
    table: u8,
    video: u8,
}

fn crc(bytes: &[u8]) -> u32 {
    bytes.iter().fold(u32::MAX, |crc, &b| {
        (0..8).fold(crc ^ (u32::from(b) << 24), |crc, _| {
            (crc << 1) ^ if crc >> 31 == 1 { 0x04c1_1db7 } else { 0 }
        })
    })
}

fn head(out: &mut Vec<u8>, pid: u16, first: bool, control: u8, count: &mut u8) {
    let [high, low] = pid.to_be_bytes();
    out.extend([0x47, high | (u8::from(first) << 6), low, control | *count]);
    *count = (*count + 1) & 15;
}

/// A table in a packet of its own.
fn section(out: &mut Vec<u8>, pid: u16, count: &mut u8, table: u8, id: u16, body: &[u8]) {
    let from = out.len();
    head(out, pid, true, 0x10, count);
    out.push(0);
    let start = out.len();
    #[allow(clippy::cast_possible_truncation)] // both tables are a few bytes
    let length = (body.len() + 9) as u8;
    let [high, low] = id.to_be_bytes();
    out.extend([table, 0xb0, length, high, low, 0xc1, 0, 0]);
    out.extend(body);
    let sum = crc(&out[start..]);
    out.extend(sum.to_be_bytes());
    out.resize(from + PACKET, 0xff);
}

/// The time with the marks between its bits.
#[allow(clippy::cast_possible_truncation)]
fn stamp(at: u64) -> [u8; 5] {
    [
        0x21 | ((at >> 29) as u8 & 0x0e),
        (at >> 22) as u8,
        0x01 | ((at >> 14) as u8 & 0xfe),
        (at >> 7) as u8,
        0x01 | ((at << 1) as u8 & 0xfe),
    ]
}

#[allow(clippy::cast_possible_truncation)]
fn clock(at: u64) -> [u8; 6] {
    [
        (at >> 25) as u8,
        (at >> 17) as u8,
        (at >> 9) as u8,
        (at >> 1) as u8,
        ((at & 1) << 7) as u8 | 0x7e,
        0,
    ]
}

impl Mux {
    /// One picture in packets. `at` counts 1/90,000 second. Before a `whole`
    /// picture, where a player can start, come the two tables.
    pub fn picture(&mut self, coded: &[u8], at: u64, whole: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(coded.len() * 21 / 20 + 4 * PACKET);
        if whole {
            let [high, low] = TABLE.to_be_bytes();
            section(
                &mut out,
                0,
                &mut self.programs,
                0,
                1,
                &[0, 1, 0xe0 | high, low],
            );
            let [high, low] = VIDEO.to_be_bytes();
            let body = [0xe0 | high, low, 0xf0, 0, 0x1b, 0xe0 | high, low, 0xf0, 0];
            section(&mut out, TABLE, &mut self.table, 2, 1, &body);
        }
        let mut data = vec![0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5];
        data.extend(stamp((at + AHEAD) % WRAP));
        // Says that a picture starts, which the encoder leaves out.
        data.extend([0, 0, 0, 1, 9, 0xf0]);
        data.extend_from_slice(coded);
        let mut left = &data[..];
        let mut first = true;
        while !left.is_empty() {
            // Flags, and in the first packet the clock.
            let mut extra = Vec::new();
            if first {
                extra.push(0x10 | if whole { 0x40 } else { 0 });
                extra.extend(clock(at % WRAP));
            }
            let room = PACKET - 4 - if extra.is_empty() { 0 } else { extra.len() + 1 };
            let fill = room.saturating_sub(left.len());
            let now = room - fill;
            if fill > 0 || !extra.is_empty() {
                head(&mut out, VIDEO, first, 0x30, &mut self.video);
                let mut fill = fill;
                if extra.is_empty() {
                    // The length takes one byte of the room, the flags another.
                    fill -= 1;
                    if fill > 0 {
                        extra.push(0);
                        fill -= 1;
                    }
                }
                extra.resize(extra.len() + fill, 0xff);
                #[allow(clippy::cast_possible_truncation)] // at most 183
                out.push(extra.len() as u8);
                out.extend(extra);
            } else {
                head(&mut out, VIDEO, first, 0x10, &mut self.video);
            }
            out.extend_from_slice(&left[..now]);
            left = &left[now..];
            first = false;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_length_fills_whole_packets_and_comes_back() {
        for length in (0..600).chain([5_000]) {
            let coded: Vec<u8> = (0..length).map(|n| (n % 251) as u8).collect();
            let mut mux = Mux::default();
            let out = mux.picture(&coded, 90_000, length % 2 == 0);
            assert_eq!(out.len() % PACKET, 0);
            let mut back = Vec::new();
            let mut next = 0;
            for p in out.chunks(PACKET) {
                assert_eq!(p[0], 0x47);
                let pid = u16::from_be_bytes([p[1] & 0x1f, p[2]]);
                if pid != VIDEO {
                    // A table with its sum has the sum zero.
                    let end = 8 + usize::from(p[7]);
                    assert_eq!(crc(&p[5..end]), 0);
                    continue;
                }
                assert_eq!(p[3] & 15, next);
                next = (next + 1) & 15;
                let skip = if p[3] & 0x20 == 0 {
                    4
                } else {
                    5 + usize::from(p[4])
                };
                back.extend_from_slice(&p[skip..]);
            }
            assert_eq!(&back[20..], &coded[..], "{length}");
        }
    }
}
