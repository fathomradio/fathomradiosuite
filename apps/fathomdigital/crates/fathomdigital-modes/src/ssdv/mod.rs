//! SSDV: small JPEG pictures in packets, as balloons and satellites send them.
//! Each packet can be read alone, so a picture with holes is still a picture.
//! Receive only.
//!
//! Written from the "SSDV" guide of the UK High Altitude Society (Philip
//! Heron, 2016). It leaves out how the check sum, the error correction, the
//! callsign and the steps of each quality are worked out. These were found in
//! a packet and in pictures of every quality that "SSDV Slow Scan Digital
//! Video" (TT7 High Altitude Balloon, 2017) shows, and in "First SSDV
//! transmission from DSLWP-B" by Daniel Estévez, EA4GPZ (2018), which says
//! what the check sum covers. No program for SSDV was looked at.

mod jpeg;

use std::collections::BTreeMap;

use crate::reed;
use jpeg::{Bits, Shape, Writer};

/// Marks the start in a stream of bytes. It is not part of a packet here.
const SYNC: u8 = 0x55;
/// A packet with error correction after it, and one without.
const REPAIRED: u8 = 0x66;
const PLAIN: u8 = 0x67;
/// Bytes after the sync byte, with the error correction.
const LONG: usize = 255;
const HEADER: usize = 14;
const CHECK: usize = 4;
/// In place of the start of the first block when none starts in a packet.
const NONE: u8 = 0xFF;
/// Most pictures that are kept.
const MOST: usize = 8;

/// One packet of a picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    /// The callsign. A letter that is not known is `?`.
    pub call: String,
    /// Number of the picture, and of the packet in it.
    pub picture: u8,
    pub number: u16,
    /// In units of 16 pixels.
    width: u8,
    height: u8,
    /// 0 to 7.
    quality: u8,
    shape: u8,
    last: bool,
    /// Where the first block starts, and which one it is.
    first: Option<(usize, u16)>,
    data: Vec<u8>,
    /// Bytes that the error correction put right.
    pub repaired: usize,
}

/// The packets in `bytes`: the information of a frame, or a stream.
#[must_use]
pub fn packets(bytes: &[u8]) -> Vec<Packet> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let marked = at == 0 || bytes[at - 1] == SYNC;
        match packet(&bytes[at..], marked) {
            Some((packet, len)) => {
                out.push(packet);
                at += len;
            }
            None => at += 1,
        }
    }
    out
}

/// The packet at the start of `bytes`, and its length. Only one that is
/// `marked` is worth a repair.
fn packet(bytes: &[u8], marked: bool) -> Option<(Packet, usize)> {
    let kind = *bytes.first()?;
    if kind == PLAIN {
        let packet = bytes.get(..LONG)?;
        return checked(packet, 0).map(|packet| (packet, LONG));
    }
    if kind != REPAIRED {
        return None;
    }
    let short = LONG - reed::PARITY;
    let packet = checked(bytes.get(..short)?, 0);
    if let Some(packet) = packet {
        // Frames with a check of their own leave the correction out.
        let next = bytes.get(short..LONG);
        let parity = reed::parity(&bytes[..short]);
        let has = next.is_some_and(|next| {
            let same = next.iter().zip(&parity).filter(|(a, b)| a == b);
            same.count() >= reed::PARITY / 2
        });
        return Some((packet, if has { LONG } else { short }));
    }
    if !marked {
        return None;
    }
    let mut word = bytes.get(..LONG)?.to_vec();
    let repaired = reed::repair(&mut word)?;
    checked(&word[..short], repaired).map(|packet| (packet, LONG))
}

fn checked(bytes: &[u8], repaired: usize) -> Option<Packet> {
    let (body, check) = bytes.split_at(bytes.len() - CHECK);
    if crc32(body).to_be_bytes() != check {
        return None;
    }
    let word = |at: usize| u16::from_be_bytes([body[at], body[at + 1]]);
    let flags = body[10];
    let (start, index) = (body[11], word(12));
    let data = body[HEADER..].to_vec();
    let first = (start != NONE && usize::from(start) < data.len() && index != u16::MAX)
        .then_some((usize::from(start), index));
    let (width, height) = (body[8], body[9]);
    if width == 0 || height == 0 {
        return None;
    }
    Some(Packet {
        call: call(u32::from_be_bytes([body[1], body[2], body[3], body[4]])),
        picture: body[5],
        number: word(6),
        width,
        height,
        quality: (flags >> 3 & 7) ^ 4,
        shape: flags & 3,
        last: flags & 4 != 0,
        first,
        data,
        repaired,
    })
}

/// The check sum of Ethernet and ZIP files.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |mut crc: u32, byte| {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = crc >> 1 ^ if crc & 1 != 0 { 0xEDB8_8320 } else { 0 };
        }
        crc
    })
}

/// Digits begin at 1 and letters at 14, the first one lowest.
fn call(mut code: u32) -> String {
    let mut out = String::new();
    while code > 0 {
        out.push(match (code % 40) as u8 {
            n @ 1..=10 => char::from(b'0' + n - 1),
            n @ 14..=39 => char::from(b'A' + n - 14),
            _ => '?',
        });
        code /= 40;
    }
    out
}

/// A picture as far as it came.
#[derive(Clone, Debug)]
pub struct Picture {
    call: String,
    number: u8,
    size: (u8, u8, u8, u8),
    started_ms: i64,
    packets: BTreeMap<u16, Packet>,
}

impl Picture {
    #[must_use]
    pub fn call(&self) -> &str {
        &self.call
    }

    #[must_use]
    pub fn number(&self) -> u8 {
        self.number
    }

    /// When its first packet came.
    #[must_use]
    pub fn started_ms(&self) -> i64 {
        self.started_ms
    }

    /// In pixels.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        (16 * u16::from(self.size.0), 16 * u16::from(self.size.1))
    }

    /// Packets that came.
    #[must_use]
    pub fn heard(&self) -> usize {
        self.packets.len()
    }

    /// Packets that are missing before the last one that came.
    #[must_use]
    pub fn missing(&self) -> usize {
        let last = self.packets.keys().next_back();
        last.map_or(0, |last| usize::from(*last) + 1 - self.packets.len())
    }

    /// The last packet of the picture came. More may be missing before it.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.packets.values().any(|packet| packet.last)
    }

    fn shape(&self) -> Shape {
        let (across, down) = [(2, 2), (1, 2), (2, 1), (1, 1)][usize::from(self.size.3)];
        Shape { across, down }
    }

    /// The picture as a JPEG file. What is missing has the color before it.
    #[must_use]
    pub fn jpeg(&self) -> Vec<u8> {
        let shape = self.shape();
        let (width, height) = self.size();
        let count = usize::from(width / 8 / u16::from(shape.across))
            * usize::from(height / 8 / u16::from(shape.down));
        let mut sets = vec![None; count];
        let mut packets = self.packets.values().peekable();
        while let Some(packet) = packets.next() {
            let Some((start, index)) = packet.first else {
                continue;
            };
            // From here to the next start, as long as no packet is missing.
            let mut bytes = packet.data[start..].to_vec();
            let (mut number, mut end) = (packet.number, None);
            while let Some(next) = packets.peek() {
                if Some(next.number) != number.checked_add(1) {
                    break;
                }
                number = next.number;
                let upto = next.first.map(|(start, _)| start);
                bytes.extend(&next.data[..upto.unwrap_or(next.data.len())]);
                if let Some((_, index)) = next.first {
                    end = Some(usize::from(index));
                    break;
                }
                packets.next();
            }
            let (mut bits, mut levels) = (Bits::new(&bytes), [0; 3]);
            let end = end.unwrap_or(count).min(count);
            for set in sets.iter_mut().take(end).skip(usize::from(index)) {
                let (blocks, whole) = jpeg::read(&mut bits, shape, &mut levels);
                *set = Some(blocks);
                if !whole {
                    break;
                }
            }
        }
        let mut writer = Writer::stuffed();
        let mut levels = [0; 3];
        for set in &sets {
            let blocks = set.clone().unwrap_or_else(|| {
                let of = |n: usize| (n + 3).saturating_sub(shape.blocks());
                (0..shape.blocks())
                    .map(|n| {
                        let mut block = [0; 64];
                        block[0] = levels[of(n)];
                        block
                    })
                    .collect()
            });
            writer.write(&blocks, shape, &mut levels);
        }
        writer.end();
        jpeg::file(width, height, shape, self.size.2, &writer.bytes)
    }
}

/// Puts packets together, from several senders at once.
#[derive(Clone, Debug, Default)]
pub struct Album {
    /// With the key of each, the one that changed last at the end.
    pictures: Vec<(u32, Picture)>,
    keys: u32,
}

impl Album {
    /// Add a packet that came at `at_ms`. Gives the picture it belongs to, with a number that is
    /// its own, or nothing when it was there already.
    pub fn add(&mut self, packet: Packet, at_ms: i64) -> Option<(u32, &Picture)> {
        let size = (packet.width, packet.height, packet.quality, packet.shape);
        let at = self.pictures.iter().position(|(_, old)| {
            (&old.call, old.number, old.size) == (&packet.call, packet.picture, size)
                // The same number with something else in it is a new picture.
                && (old.packets.get(&packet.number)).is_none_or(|known| known.data == packet.data)
        });
        let (key, mut picture) = match at {
            Some(at) => self.pictures.remove(at),
            None => {
                self.keys += 1;
                let picture = Picture {
                    call: packet.call.clone(),
                    number: packet.picture,
                    size,
                    started_ms: at_ms,
                    packets: BTreeMap::new(),
                };
                (self.keys, picture)
            }
        };
        let new = picture.packets.insert(packet.number, packet).is_none();
        self.pictures.push((key, picture));
        if self.pictures.len() > MOST {
            self.pictures.remove(0);
        }
        let (key, picture) = self.pictures.last()?;
        new.then_some((*key, picture))
    }

    /// Those that are kept, the one that changed last at the end.
    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        self.pictures.iter().map(|(_, picture)| picture)
    }
}

/// A made-up picture of colored steps in packets, for checks. They have their
/// sync byte and their error correction.
#[must_use]
pub fn made_up(call: &str, picture: u8, width: u8, height: u8) -> Vec<Vec<u8>> {
    const DATA: usize = LONG - reed::PARITY - CHECK - HEADER;
    let shape = Shape { across: 2, down: 2 };
    let count = usize::from(width) * usize::from(height);
    let set = |n: usize| -> Vec<jpeg::Block> {
        let (x, y) = (n % usize::from(width), n / usize::from(width));
        (0..shape.blocks())
            .map(|b| {
                let mut block = [0; 64];
                block[0] = match b {
                    0..=3 => (x * 6) as i16 - 30 + 4 * (b as i16 % 2),
                    4 => (y * 5) as i16 - 25,
                    _ => 20 - (y * 5) as i16,
                };
                if b < 4 {
                    block[1] = (n * 7 % 11) as i16 - 5;
                    block[2] = (n * 5 % 13) as i16 - 6;
                    block[(3 + n * 3) % 60 + 3] = (n % 5) as i16 - 2;
                }
                block
            })
            .collect()
    };
    let code = call.bytes().rev().fold(0u32, |code, c| {
        let n = match c {
            b'0'..=b'9' => c - b'0' + 1,
            b'A'..=b'Z' => c - b'A' + 14,
            _ => 0,
        };
        code * 40 + u32::from(n)
    });
    let mut out: Vec<Vec<u8>> = Vec::new();
    // What did not fit into the packet before.
    let (mut rest, mut n): (Vec<u8>, usize) = (Vec::new(), 0);
    while n < count || !rest.is_empty() {
        let mut data: Vec<u8> = rest.drain(..rest.len().min(DATA)).collect();
        let first = (data.len() < DATA && n < count).then_some((data.len(), n));
        if first.is_some() {
            let mut writer = Writer::default();
            let mut levels = [0; 3];
            while data.len() + writer.bytes.len() < DATA && n < count {
                writer.write(&set(n), shape, &mut levels);
                n += 1;
            }
            writer.end();
            data.extend(&writer.bytes);
            rest = data.split_off(data.len().min(DATA));
        }
        data.resize(DATA, 0);
        let last = u8::from(n == count && rest.is_empty());
        let mut packet = vec![REPAIRED];
        packet.extend(code.to_be_bytes());
        packet.push(picture);
        packet.extend((out.len() as u16).to_be_bytes());
        packet.extend([width, height, last << 2]);
        let (start, index) = first.map_or((NONE, u16::MAX), |(at, n)| (at as u8, n as u16));
        packet.push(start);
        packet.extend(index.to_be_bytes());
        packet.extend(data);
        packet.extend(crc32(&packet).to_be_bytes());
        packet.extend(reed::parity(&packet));
        packet.insert(0, SYNC);
        out.push(packet);
    }
    out
}
