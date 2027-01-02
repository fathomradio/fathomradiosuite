// The tree of codes and its upkeep are translated from Winlink-Compression
// (WinlinkSupport.vb, February 2018), https://github.com/ARSFI/Winlink-Compression
//
// Copyright (c) Amateur Radio Safety Foundation, Inc. All rights reserved.
// Under the BSD 3-Clause License, whose text is in
// licenses/Winlink-Compression.txt.

//! LZHUF, the compression of B2F messages.
//!
//! Text that was seen in the last 2 KB is named by its distance and length.
//! These and single bytes are written in a Huffman code that both sides
//! adapt after each symbol, in the same way to the last bit.
//!
//! In front are a CRC-16 of all that follows and the length of the text, both
//! with the low byte first.

/// How far back a match may begin, and a little more.
const WINDOW: usize = 2048;
/// The longest match.
const LONGEST: usize = 60;
/// A match this short is not worth naming.
const THRESHOLD: usize = 2;
/// 256 bytes, then each length from 3 to 60.
const SYMBOLS: usize = 256 - THRESHOLD + LONGEST;
const NODES: usize = SYMBOLS * 2 - 1;
const ROOT: usize = NODES - 1;
/// The counts are halved when the root reaches this.
const MOST: u32 = 0x8000;
/// How many earlier places are tried for a match.
const TRIES: usize = 256;

/// How long the code for the upper six bits of a distance is: so many codes
/// of each length, in order.
const DISTANCE_CODES: [(u8, usize); 6] = [(3, 1), (4, 3), (5, 8), (6, 12), (7, 24), (8, 16)];

/// The code for the upper six bits of each distance, at the top of a byte,
/// and its length.
fn distance_codes() -> [(u8, u8); 64] {
    let mut codes = [(0, 0); 64];
    let (mut next, mut at) = (0_u16, 0);
    for (bits, count) in DISTANCE_CODES {
        for _ in 0..count {
            codes[at] = (next as u8, bits);
            next += 0x100 >> bits;
            at += 1;
        }
    }
    codes
}

/// CRC-16 with the polynomial 0x1021, starting from zero.
fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0, |crc, byte| {
        (0..8).fold(crc ^ (u16::from(*byte) << 8), |crc, _| {
            if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            }
        })
    })
}

/// The code that adapts. Nodes are in order of their counts, and the two
/// children of a node are neighbours.
struct Tree {
    count: [u32; NODES + 1],
    /// Of each node, and after them of each symbol.
    parent: [usize; NODES + SYMBOLS],
    /// The first child, or a symbol plus `NODES`.
    child: [usize; NODES],
}

impl Tree {
    fn new() -> Self {
        let mut tree = Self {
            count: [0; NODES + 1],
            parent: [0; NODES + SYMBOLS],
            child: [0; NODES],
        };
        for symbol in 0..SYMBOLS {
            tree.count[symbol] = 1;
            tree.child[symbol] = symbol + NODES;
            tree.parent[symbol + NODES] = symbol;
        }
        for node in SYMBOLS..NODES {
            let first = (node - SYMBOLS) * 2;
            tree.count[node] = tree.count[first] + tree.count[first + 1];
            tree.child[node] = first;
            tree.parent[first] = node;
            tree.parent[first + 1] = node;
        }
        tree.count[NODES] = u32::MAX;
        tree
    }

    /// Halve the counts of the symbols and build the tree anew.
    fn rebuild(&mut self) {
        let mut leaves = 0;
        for node in 0..NODES {
            if self.child[node] >= NODES {
                self.count[leaves] = self.count[node].div_ceil(2);
                self.child[leaves] = self.child[node];
                leaves += 1;
            }
        }
        for node in SYMBOLS..NODES {
            let first = (node - SYMBOLS) * 2;
            let count = self.count[first] + self.count[first + 1];
            let mut place = node;
            while count < self.count[place - 1] {
                place -= 1;
            }
            self.count.copy_within(place..node, place + 1);
            self.child.copy_within(place..node, place + 1);
            self.count[place] = count;
            self.child[place] = first;
        }
        for node in 0..NODES {
            self.adopt(node);
        }
    }

    /// Tell the children of `node` where it is.
    fn adopt(&mut self, node: usize) {
        let child = self.child[node];
        self.parent[child] = node;
        if child < NODES {
            self.parent[child + 1] = node;
        }
    }

    /// Count `symbol` once more.
    fn update(&mut self, symbol: usize) {
        if self.count[ROOT] == MOST {
            self.rebuild();
        }
        let mut node = self.parent[symbol + NODES];
        loop {
            self.count[node] += 1;
            let count = self.count[node];
            if count > self.count[node + 1] {
                let mut place = node + 1;
                while count > self.count[place + 1] {
                    place += 1;
                }
                self.count.swap(node, place);
                self.child.swap(node, place);
                self.adopt(node);
                self.adopt(place);
                node = place;
            }
            node = self.parent[node];
            if node == 0 {
                return;
            }
        }
    }
}

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    used: usize,
}

impl BitWriter {
    fn push(&mut self, bit: bool) {
        if self.used == 0 {
            self.bytes.push(0);
        }
        if bit {
            *self.bytes.last_mut().expect("just pushed") |= 0x80 >> self.used;
        }
        self.used = (self.used + 1) % 8;
    }

    /// The lowest `count` bits of `value`, the highest of them first.
    fn number(&mut self, value: usize, count: u8) {
        for bit in (0..count).rev() {
            self.push(value >> bit & 1 == 1);
        }
    }

    fn symbol(&mut self, tree: &mut Tree, symbol: usize) {
        let mut path = Vec::with_capacity(16);
        let mut node = tree.parent[symbol + NODES];
        while node != ROOT {
            path.push(node & 1 == 1);
            node = tree.parent[node];
        }
        path.iter().rev().for_each(|bit| self.push(*bit));
        tree.update(symbol);
    }
}

struct BitReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl BitReader<'_> {
    fn bit(&mut self) -> Result<usize, &'static str> {
        let byte = self.bytes.get(self.at / 8).ok_or("it ends too early")?;
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        Ok(usize::from(bit))
    }

    fn number(&mut self, count: u8) -> Result<usize, &'static str> {
        (0..count).try_fold(0, |value, _| Ok(value << 1 | self.bit()?))
    }

    fn symbol(&mut self, tree: &mut Tree) -> Result<usize, &'static str> {
        let mut node = tree.child[ROOT];
        while node < NODES {
            node = tree.child[node + self.bit()?];
        }
        tree.update(node - NODES);
        Ok(node - NODES)
    }

    /// How far back a match begins, less one.
    fn distance(&mut self) -> Result<usize, &'static str> {
        let (mut code, mut first, mut base) = (0, 0, 0);
        let mut length = 0;
        for (bits, count) in DISTANCE_CODES {
            let more = bits - length;
            code = code << more | self.number(more)?;
            first <<= more;
            length = bits;
            if code < first + count {
                return Ok((base + code - first) << 6 | self.number(6)?);
            }
            first += count;
            base += count;
        }
        Err("it has a distance that does not exist")
    }
}

/// Earlier places of each group of three bytes.
struct Places {
    newest: Vec<usize>,
    before: Vec<usize>,
}

const NOWHERE: usize = usize::MAX;

impl Places {
    fn new(length: usize) -> Self {
        Self {
            newest: vec![NOWHERE; 1 << 14],
            before: vec![NOWHERE; length],
        }
    }

    fn key(text: &[u8], at: usize) -> Option<usize> {
        let [a, b, c] = *text.get(at..at + 3)? else {
            return None;
        };
        let mixed = (usize::from(a) << 10) ^ (usize::from(b) << 5) ^ usize::from(c);
        Some(mixed & 0x3fff)
    }

    fn add(&mut self, text: &[u8], at: usize) {
        if let Some(key) = Self::key(text, at) {
            self.before[at] = std::mem::replace(&mut self.newest[key], at);
        }
    }

    /// The length and distance of the longest match for what is at `at`.
    fn find(&self, text: &[u8], at: usize) -> (usize, usize) {
        let mut best = (0, 0);
        let Some(key) = Self::key(text, at) else {
            return best;
        };
        let ahead = &text[at..text.len().min(at + LONGEST)];
        let mut place = self.newest[key];
        for _ in 0..TRIES {
            if place == NOWHERE || at - place > WINDOW - LONGEST {
                break;
            }
            let same = ahead.iter().zip(&text[place..]);
            let length = same.take_while(|(a, b)| a == b).count();
            if length > best.0 {
                best = (length, at - place);
            }
            if length == ahead.len() {
                break;
            }
            place = self.before[place];
        }
        best
    }
}

/// Compress `text`, with its CRC and length in front.
///
/// # Panics
///
/// `text` is 4 GB or longer.
#[must_use]
pub fn compress(text: &[u8]) -> Vec<u8> {
    let codes = distance_codes();
    let (mut tree, mut places) = (Tree::new(), Places::new(text.len()));
    let mut bits = BitWriter::default();
    let mut at = 0;
    while at < text.len() {
        let (length, distance) = places.find(text, at);
        let taken = if length > THRESHOLD {
            bits.symbol(&mut tree, 255 - THRESHOLD + length);
            let (code, count) = codes[(distance - 1) >> 6];
            bits.number(usize::from(code >> (8 - count)), count);
            bits.number((distance - 1) & 0x3f, 6);
            length
        } else {
            bits.symbol(&mut tree, usize::from(text[at]));
            1
        };
        (at..at + taken).for_each(|at| places.add(text, at));
        at += taken;
    }
    let length = u32::try_from(text.len()).expect("a message is far shorter");
    let mut body = length.to_le_bytes().to_vec();
    body.append(&mut bits.bytes);
    let mut packed = crc16(&body).to_le_bytes().to_vec();
    packed.append(&mut body);
    packed
}

/// The text in `packed`, which may be `most` bytes long.
///
/// # Errors
///
/// The CRC is wrong, the text is longer, or the data make no sense.
pub fn expand(packed: &[u8], most: usize) -> Result<Vec<u8>, &'static str> {
    let (crc, body) = packed.split_first_chunk().ok_or("it is too short")?;
    let (length, coded) = body.split_first_chunk().ok_or("it is too short")?;
    if u16::from_le_bytes(*crc) != crc16(body) {
        return Err("its checksum is wrong");
    }
    let length = u32::from_le_bytes(*length) as usize;
    if length > most {
        return Err("it is too long");
    }
    let mut tree = Tree::new();
    let mut bits = BitReader {
        bytes: coded,
        at: 0,
    };
    // Before the text, the window holds spaces.
    let mut text = vec![b' '; WINDOW];
    let whole = WINDOW + length;
    while text.len() < whole {
        let symbol = bits.symbol(&mut tree)?;
        if let Ok(byte) = u8::try_from(symbol) {
            text.push(byte);
            continue;
        }
        let from = text.len() - bits.distance()? % WINDOW - 1;
        let count = symbol + THRESHOLD - 255;
        for at in from..from + count {
            text.push(text[at]);
        }
    }
    text.truncate(whole);
    text.drain(..WINDOW);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(length: usize) -> Vec<u8> {
        let mut x = 1_u32;
        let next = |_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        };
        (0..length).map(next).collect()
    }

    #[test]
    fn the_checksum_and_the_distances_are_the_published_ones() {
        assert_eq!(crc16(b"123456789"), 0x31c3);
        let codes = distance_codes();
        assert_eq!(codes[0], (0x00, 3));
        assert_eq!((codes[1], codes[3]), ((0x20, 4), (0x40, 4)));
        assert_eq!((codes[4], codes[12]), ((0x50, 5), (0x90, 6)));
        assert_eq!(
            (codes[24], codes[48], codes[63]),
            ((0xc0, 7), (0xf0, 8), (0xff, 8))
        );
    }

    #[test]
    fn what_was_compressed_comes_back() {
        let words = "Net at 1900 UTC. All stations report to N0CALL. ".repeat(900);
        for text in [
            Vec::new(),
            b"x".to_vec(),
            vec![b' '; 5_000],
            noise(3_000),
            // Long enough that the counts are halved.
            noise(70_000),
            words.into_bytes(),
        ] {
            let packed = compress(&text);
            assert_eq!(expand(&packed, text.len()).as_ref(), Ok(&text));
        }
        assert!(compress(&vec![b'a'; 6_000]).len() < 200);
    }

    #[test]
    fn damage_never_passes_and_never_panics() {
        let packed = compress(&b"QTC 1 de N0CALL in FN31, all well here. ".repeat(4));
        for at in 0..packed.len() {
            let mut bad = packed.clone();
            bad[at] ^= 0x11;
            assert!(expand(&bad, 1_000).is_err());
            assert!(expand(&packed[..at], 1_000).is_err());
            // With a checksum that fits the damage.
            let crc = crc16(&bad[2..]).to_le_bytes();
            bad[..2].copy_from_slice(&crc);
            let _ = expand(&bad, 1_000);
        }
        assert_eq!(expand(&packed, 100), Err("it is too long"));
    }
}
