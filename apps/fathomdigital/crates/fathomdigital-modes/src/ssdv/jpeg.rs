//! The part of JPEG that SSDV has: sequential, 8 bits, with the usual tables
//! of ITU-T T.81, annex K. Pictures are not turned into colors here. Their
//! numbers go from the packets into a JPEG file as they are.

/// Numbers of the 8 by 8 blocks, in the order they are sent.
pub type Block = [i16; 64];

/// How many codes there are of each length, and what they stand for.
type Codes = ([u8; 16], &'static [u8]);

const DC: [Codes; 2] = [
    (
        [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    ),
    (
        [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0],
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    ),
];
const AC: [Codes; 2] = [
    (
        [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125],
        b"\x01\x02\x03\x00\x04\x11\x05\x12\x21\x31\x41\x06\x13\x51\x61\x07\x22\x71\x14\x32\x81\x91\xa1\x08\x23\x42\xb1\xc1\x15\x52\xd1\xf0\x24\x33\x62\x72\x82\x09\x0a\x16\x17\x18\x19\x1a\x25\x26\x27\x28\x29\x2a\x34\x35\x36\x37\x38\x39\x3a\x43\x44\x45\x46\x47\x48\x49\x4a\x53\x54\x55\x56\x57\x58\x59\x5a\x63\x64\x65\x66\x67\x68\x69\x6a\x73\x74\x75\x76\x77\x78\x79\x7a\x83\x84\x85\x86\x87\x88\x89\x8a\x92\x93\x94\x95\x96\x97\x98\x99\x9a\xa2\xa3\xa4\xa5\xa6\xa7\xa8\xa9\xaa\xb2\xb3\xb4\xb5\xb6\xb7\xb8\xb9\xba\xc2\xc3\xc4\xc5\xc6\xc7\xc8\xc9\xca\xd2\xd3\xd4\xd5\xd6\xd7\xd8\xd9\xda\xe1\xe2\xe3\xe4\xe5\xe6\xe7\xe8\xe9\xea\xf1\xf2\xf3\xf4\xf5\xf6\xf7\xf8\xf9\xfa",
    ),
    (
        [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119],
        b"\x00\x01\x02\x03\x11\x04\x05\x21\x31\x06\x12\x41\x51\x07\x61\x71\x13\x22\x32\x81\x08\x14\x42\x91\xa1\xb1\xc1\x09\x23\x33\x52\xf0\x15\x62\x72\xd1\x0a\x16\x24\x34\xe1\x25\xf1\x17\x18\x19\x1a\x26\x27\x28\x29\x2a\x35\x36\x37\x38\x39\x3a\x43\x44\x45\x46\x47\x48\x49\x4a\x53\x54\x55\x56\x57\x58\x59\x5a\x63\x64\x65\x66\x67\x68\x69\x6a\x73\x74\x75\x76\x77\x78\x79\x7a\x82\x83\x84\x85\x86\x87\x88\x89\x8a\x92\x93\x94\x95\x96\x97\x98\x99\x9a\xa2\xa3\xa4\xa5\xa6\xa7\xa8\xa9\xaa\xb2\xb3\xb4\xb5\xb6\xb7\xb8\xb9\xba\xc2\xc3\xc4\xc5\xc6\xc7\xc8\xc9\xca\xd2\xd3\xd4\xd5\xd6\xd7\xd8\xd9\xda\xe2\xe3\xe4\xe5\xe6\xe7\xe8\xe9\xea\xf2\xf3\xf4\xf5\xf6\xf7\xf8\xf9\xfa",
    ),
];

/// Steps for brightness and for color, in the order they are sent.
const STEPS: [[u8; 64]; 2] = [
    [
        16, 11, 12, 14, 12, 10, 16, 14, 13, 14, 18, 17, 16, 19, 24, 40, 26, 24, 22, 22, 24, 49, 35,
        37, 29, 40, 58, 51, 61, 60, 57, 51, 56, 55, 64, 72, 92, 78, 64, 68, 87, 69, 55, 56, 80,
        109, 81, 87, 95, 98, 103, 104, 103, 62, 77, 113, 121, 112, 100, 120, 92, 101, 103, 99,
    ],
    [
        17, 18, 18, 24, 21, 24, 47, 26, 26, 47, 99, 66, 56, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];
/// What the steps are multiplied by at each quality, in percent. The highest
/// step is 255, so the lowest quality has only that one.
const SCALES: [u32; 8] = [5_000, 357, 172, 116, 100, 58, 28, 0];

/// The steps of `quality`, 0 to 7. SSDV begins with those for half the usual
/// step, rounded, and doubles them.
fn steps(quality: u8, color: usize) -> [u8; 64] {
    let scale = SCALES[usize::from(quality & 7)];
    STEPS[color].map(|step| {
        let half = (u32::from(step) * 50 + 50) / 100;
        ((2 * half * scale + 50) / 100).clamp(1, 255) as u8
    })
}

/// A shape of the blocks that belong together, and with it which of them are
/// brightness and which color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Blocks of brightness side by side, and over each other.
    pub across: u8,
    pub down: u8,
}

impl Shape {
    pub fn blocks(self) -> usize {
        usize::from(self.across * self.down) + 2
    }

    /// 0 is brightness, and the last two blocks are the two colors.
    fn part(self, block: usize) -> usize {
        (block + 3).saturating_sub(self.blocks())
    }
}

/// The codes as they are read: for each length the first code, the first
/// place, and how many.
fn find(codes: &Codes, bits: &mut Bits<'_>) -> Option<u8> {
    let (mut code, mut first, mut place) = (0u32, 0u32, 0usize);
    for count in codes.0 {
        code = code << 1 | bits.take(1)?;
        let count = u32::from(count);
        if code < first + count {
            return codes.1.get(place + (code - first) as usize).copied();
        }
        place += count as usize;
        first = (first + count) << 1;
    }
    None
}

/// The code of `value` and its length.
fn code_of(codes: &Codes, value: u8) -> (u32, u8) {
    let (mut code, mut place) = (0, 0);
    for (n, count) in codes.0.into_iter().enumerate() {
        for _ in 0..count {
            if codes.1[place] == value {
                return (code, n as u8 + 1);
            }
            code += 1;
            place += 1;
        }
        code <<= 1;
    }
    unreachable!("every number that is kept has a code")
}

/// Bits of bytes that are not stuffed.
pub struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn take(&mut self, count: u8) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = *self.bytes.get(self.at / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }

    /// A number of `size` bits: those below the middle are negative.
    fn number(&mut self, size: u8) -> Option<i16> {
        let value = self.take(size)? as i32;
        let low = size > 0 && value < 1 << (size - 1);
        Some((if low { value + 1 - (1 << size) } else { value }) as i16)
    }
}

/// Read blocks that belong together. Those that end early are given with what
/// was read of them, and `false`. `levels` are the last ones of each part.
pub fn read(bits: &mut Bits<'_>, shape: Shape, levels: &mut [i16; 3]) -> (Vec<Block>, bool) {
    let mut blocks = Vec::with_capacity(shape.blocks());
    let mut whole = true;
    for n in 0..shape.blocks() {
        let part = shape.part(n);
        let mut block = [0; 64];
        if whole {
            whole = read_block(bits, part, &mut levels[part], &mut block).is_some();
        }
        block[0] = levels[part];
        blocks.push(block);
    }
    (blocks, whole)
}

fn read_block(bits: &mut Bits<'_>, part: usize, level: &mut i16, block: &mut Block) -> Option<()> {
    let color = part.min(1);
    let size = find(&DC[color], bits)?;
    *level = level.wrapping_add(bits.number(size)?).clamp(-2_047, 2_047);
    let mut n = 1;
    while n < 64 {
        let code = find(&AC[color], bits)?;
        let (zeros, size) = (usize::from(code >> 4), code & 15);
        match (zeros, size) {
            (0, 0) => break,
            (15, 0) => n += 16,
            (_, 0) => return None,
            _ => {
                n += zeros;
                *block.get_mut(n)? = bits.number(size)?;
                n += 1;
            }
        }
    }
    Some(())
}

/// Bits on their way into bytes.
#[derive(Default)]
pub struct Writer {
    pub bytes: Vec<u8>,
    left: u8,
    /// Put a zero after each byte of ones, as a file wants it.
    stuffed: bool,
}

impl Writer {
    /// For [`file`].
    pub fn stuffed() -> Self {
        Self {
            stuffed: true,
            ..Self::default()
        }
    }

    fn put(&mut self, value: u32, count: u8) {
        for n in (0..count).rev() {
            if self.left == 0 {
                self.bytes.push(0);
                self.left = 8;
            }
            self.left -= 1;
            if value >> n & 1 != 0 {
                *self.bytes.last_mut().expect("one was pushed") |= 1 << self.left;
            }
            if self.left == 0 && self.stuffed && self.bytes.last() == Some(&0xFF) {
                self.bytes.push(0);
            }
        }
    }

    fn number(&mut self, value: i16, size: u8) {
        let value = i32::from(value);
        let value = if value < 0 {
            value - 1 + (1 << size)
        } else {
            value
        };
        self.put(value as u32, size);
    }

    /// Fill the last byte with ones.
    pub fn end(&mut self) {
        self.put(0xFF, self.left);
    }

    /// Write blocks that belong together.
    pub fn write(&mut self, blocks: &[Block], shape: Shape, levels: &mut [i16; 3]) {
        let size_of = |value: i16| (16 - value.unsigned_abs().leading_zeros()) as u8;
        for (n, block) in blocks.iter().enumerate() {
            let part = shape.part(n);
            let color = part.min(1);
            let step = block[0] - levels[part];
            levels[part] = block[0];
            let (code, length) = code_of(&DC[color], size_of(step));
            self.put(code, length);
            self.number(step, size_of(step));
            let mut zeros = 0;
            for &value in &block[1..] {
                if value == 0 {
                    zeros += 1;
                    continue;
                }
                while zeros > 15 {
                    let (code, length) = code_of(&AC[color], 0xF0);
                    self.put(code, length);
                    zeros -= 16;
                }
                let size = size_of(value);
                let (code, length) = code_of(&AC[color], zeros << 4 | size);
                self.put(code, length);
                self.number(value, size);
                zeros = 0;
            }
            if zeros > 0 {
                let (code, length) = code_of(&AC[color], 0);
                self.put(code, length);
            }
        }
    }
}

/// A whole file. `scan` was written with [`Writer::stuffed`].
pub fn file(width: u16, height: u16, shape: Shape, quality: u8, scan: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    let mut part = |mark: u8, body: &[u8]| {
        out.extend([0xFF, mark]);
        out.extend((body.len() as u16 + 2).to_be_bytes());
        out.extend(body);
    };
    part(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    for color in 0..2 {
        part(0xDB, &[&[color as u8][..], &steps(quality, color)].concat());
    }
    let mut frame = vec![8];
    frame.extend(height.to_be_bytes());
    frame.extend(width.to_be_bytes());
    let first = shape.across << 4 | shape.down;
    frame.extend([3, 1, first, 0, 2, 0x11, 1, 3, 0x11, 1]);
    part(0xC0, &frame);
    for color in 0..2 {
        for (kind, codes) in [(0, &DC[color]), (0x10, &AC[color])] {
            part(
                0xC4,
                &[&[kind | color as u8][..], &codes.0, codes.1].concat(),
            );
        }
    }
    part(0xDA, &[3, 1, 0, 2, 0x11, 3, 0x11, 0, 63, 0]);
    out.extend(scan);
    out.extend([0xFF, 0xD9]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_come_back_as_they_were() {
        let shape = Shape { across: 2, down: 1 };
        let mut seed = 5u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 16
        };
        let sets: Vec<Vec<Block>> = (0..200)
            .map(|_| {
                (0..shape.blocks())
                    .map(|_| {
                        let mut block = [0; 64];
                        block[0] = (next() % 2_000) as i16 - 1_000;
                        for _ in 0..next() % 20 {
                            block[1 + next() as usize % 63] = (next() % 2_046) as i16 - 1_023;
                        }
                        block
                    })
                    .collect()
            })
            .collect();
        let mut writer = Writer::default();
        let mut levels = [0; 3];
        for blocks in &sets {
            writer.write(blocks, shape, &mut levels);
        }
        writer.end();
        let mut bits = Bits::new(&writer.bytes);
        let mut levels = [0; 3];
        for blocks in &sets {
            assert_eq!(
                &read(&mut bits, shape, &mut levels),
                &(blocks.clone(), true)
            );
        }
        // What is left is no whole block.
        assert!(!read(&mut bits, shape, &mut levels).1);
    }

    /// The first steps in the files that a program made at each quality.
    #[test]
    fn the_steps_are_those_of_published_pictures() {
        for (quality, first) in [
            [255, 255, 255, 255, 255, 255],
            [57, 43, 43, 50, 43, 36],
            [28, 21, 21, 24, 21, 17],
            [19, 14, 14, 16, 14, 12],
            [16, 12, 12, 14, 12, 10],
            [9, 7, 7, 8, 7, 6],
            [4, 3, 3, 4, 3, 3],
            [1, 1, 1, 1, 1, 1],
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(steps(quality as u8, 0)[..6], first, "{quality}");
        }
        assert_eq!(steps(1, 1)[..8], [64, 64, 64, 86, 79, 86, 171, 93]);
    }
}
