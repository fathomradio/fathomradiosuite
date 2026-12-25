//! The error correction of a FUNcube frame: 256 bytes become 5200 bits and
//! back. From "Proposed Coded AO-40 Telemetry Format", version 1.2, by Phil
//! Karn, KA9Q.
//!
//! The bytes are dealt to two Reed-Solomon codewords of 128 and 32 bytes,
//! scrambled, dealt back, coded at half rate with K = 7 and written into 80
//! rows of 65 bits. The first row is always the same, and a frame is sent
//! column by column.

/// Bytes in a frame.
pub const BYTES: usize = 256;
/// Bits on the air for one.
pub const BITS: usize = ROWS * COLUMNS;
/// Every this many bits one is known.
pub const ROWS: usize = 80;
/// How many bits are known.
pub const COLUMNS: usize = 65;

/// The first row.
const KNOWN: &[u8; COLUMNS] = b"11111110000111011110010110010010000001000100110001011101011011000";

const PARITY: usize = 32;
/// Bytes of one codeword.
const WORD: usize = BYTES / 2 + PARITY;
/// The generator's roots are the powers 11 times 112 to 143 of the field's
/// element 2.
const STRIDE: usize = 11;
const FIRST: usize = 112;

/// The known bit of a column.
pub fn known(column: usize) -> bool {
    KNOWN[column] == b'1'
}

/// The field with x^8 + x^7 + x^2 + x + 1.
struct Field {
    power: [u8; 255],
    log: [u8; 256],
}

const FIELD: Field = {
    let (mut power, mut log) = ([0; 255], [0; 256]);
    let (mut n, mut x) = (0, 1u16);
    while n < 255 {
        power[n] = x as u8;
        log[x as usize] = n as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x187;
        }
        n += 1;
    }
    Field { power, log }
};

fn power(n: usize) -> u8 {
    FIELD.power[n % 255]
}

fn times(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    power(usize::from(FIELD.log[usize::from(a)]) + usize::from(FIELD.log[usize::from(b)]))
}

fn inverse(a: u8) -> u8 {
    power(255 - usize::from(FIELD.log[usize::from(a)]))
}

/// The value of a polynomial, lowest power first.
fn value(polynomial: &[u8], x: u8) -> u8 {
    polynomial.iter().rev().fold(0, |sum, c| times(sum, x) ^ c)
}

/// The generator polynomial, lowest power first.
fn generator() -> [u8; PARITY + 1] {
    let mut g = [0; PARITY + 1];
    g[0] = 1;
    for j in 0..PARITY {
        let root = power(STRIDE * (FIRST + j));
        for n in (0..=j + 1).rev() {
            g[n] = times(g[n], root) ^ if n > 0 { g[n - 1] } else { 0 };
        }
    }
    g
}

/// The parity bytes of `data`, in the order they are sent.
fn parity(data: &[u8]) -> [u8; PARITY] {
    let g = generator();
    let mut rest = [0; PARITY];
    for byte in data {
        let out = byte ^ rest[0];
        rest.rotate_left(1);
        rest[PARITY - 1] = 0;
        for (n, r) in rest.iter_mut().enumerate() {
            *r ^= times(out, g[PARITY - 1 - n]);
        }
    }
    rest
}

fn syndromes(word: &[u8; WORD]) -> [u8; PARITY] {
    std::array::from_fn(|j| {
        let root = power(STRIDE * (FIRST + j));
        word.iter().fold(0, |sum, byte| times(sum, root) ^ byte)
    })
}

/// Repair up to 16 bytes. Says how many were wrong, or nothing when there
/// were too many.
fn repair(word: &mut [u8; WORD]) -> Option<usize> {
    let s = syndromes(word);
    if s == [0; PARITY] {
        return Some(0);
    }
    // Berlekamp and Massey: the shortest polynomial that makes the syndromes.
    let mut locator = [0u8; PARITY + 1];
    locator[0] = 1;
    let mut before = locator;
    let (mut len, mut gap, mut last) = (0, 1, 1u8);
    for n in 0..PARITY {
        let miss = (0..=len).fold(0, |sum, k| sum ^ times(locator[k], s[n - k]));
        if miss == 0 {
            gap += 1;
            continue;
        }
        let scale = times(miss, inverse(last));
        let old = locator;
        for k in gap..=PARITY {
            locator[k] ^= times(scale, before[k - gap]);
        }
        if 2 * len <= n {
            len = n + 1 - len;
            before = old;
            last = miss;
            gap = 1;
        } else {
            gap += 1;
        }
    }
    if len > PARITY / 2 {
        return None;
    }
    let mut evaluator = [0u8; PARITY];
    for (n, e) in evaluator.iter_mut().enumerate() {
        *e = (0..=n).fold(0, |sum, k| sum ^ times(locator[k], s[n - k]));
    }
    // The slope: in this field only the odd powers are left.
    let slope: Vec<u8> = (0..PARITY)
        .map(|n| if n % 2 == 0 { locator[n + 1] } else { 0 })
        .collect();
    let mut wrong = 0;
    for (at, byte) in word.iter_mut().enumerate() {
        let place = STRIDE * (WORD - 1 - at) % 255;
        let back = power(255 - place);
        if value(&locator, back) != 0 {
            continue;
        }
        let bend = value(&slope, back);
        if bend == 0 {
            return None;
        }
        // The place to the power 1 - 112.
        let scale = power((255 - place) * (FIRST - 1));
        *byte ^= times(scale, times(value(&evaluator, back), inverse(bend)));
        wrong += 1;
    }
    (wrong == len && syndromes(word) == [0; PARITY]).then_some(wrong)
}

/// The scrambler of x^8 + x^7 + x^5 + x^3 + 1, started with ones.
fn scramble(bytes: &mut [u8]) {
    let mut next = [true; 8];
    for byte in bytes {
        let mut mask = 0;
        for _ in 0..8 {
            mask = mask << 1 | u8::from(next[0]);
            let new = next[7] ^ next[5] ^ next[3] ^ next[0];
            next.rotate_left(1);
            next[7] = new;
        }
        *byte ^= mask;
    }
}

/// The bits of a frame in the order they are sent.
pub fn encode(data: &[u8; BYTES]) -> Vec<bool> {
    let half = |odd: usize| -> Vec<u8> { data.iter().skip(odd).step_by(2).copied().collect() };
    let (even, odd) = (parity(&half(0)), parity(&half(1)));
    let mut bytes = data.to_vec();
    bytes.extend(even.iter().zip(&odd).flat_map(|(a, b)| [*a, *b]));
    scramble(&mut bytes);
    let bits: Vec<bool> = bytes
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |n| byte >> n & 1 != 0))
        .collect();
    let mut table = vec![false; BITS];
    for (column, bit) in table[..COLUMNS].iter_mut().enumerate() {
        *bit = known(column);
    }
    let coded = fathom_fec::encode(&bits);
    for (n, (bit, coded)) in table[COLUMNS..].iter_mut().zip(coded).enumerate() {
        // The second of each two is sent upside down.
        *bit = coded ^ (n % 2 == 1);
    }
    (0..BITS)
        .map(|n| table[n % ROWS * COLUMNS + n / ROWS])
        .collect()
}

/// The frame in `levels`, above 0 for a 1, in the order they were heard. Also
/// how many bytes the outer code repaired. Nothing when it could not.
pub fn decode(levels: &[f32]) -> Option<([u8; BYTES], usize)> {
    let count = 8 * 2 * WORD;
    let coded: Vec<f32> = (0..2 * (count + fathom_fec::TAIL))
        .map(|n| {
            let at = n + COLUMNS;
            let level = levels[at % COLUMNS * ROWS + at / COLUMNS];
            // The code wants 0 above.
            if n % 2 == 1 {
                level
            } else {
                -level
            }
        })
        .collect();
    let bits = fathom_fec::decode(&coded, count).ok()?;
    let mut bytes: Vec<u8> = bits
        .chunks(8)
        .map(|bits| bits.iter().fold(0, |byte, bit| byte << 1 | u8::from(*bit)))
        .collect();
    scramble(&mut bytes);
    let mut data = [0; BYTES];
    let mut repaired = 0;
    for half in 0..2 {
        let mut word: [u8; WORD] = std::array::from_fn(|n| bytes[2 * n + half]);
        repaired += repair(&mut word)?;
        for (n, byte) in word[..BYTES / 2].iter().enumerate() {
            data[2 * n + half] = *byte;
        }
    }
    Some((data, repaired))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table in the description, as powers of 2 in the field.
    #[test]
    fn the_generator_is_the_published_one() {
        let half = [
            0, 249, 59, 66, 4, 43, 126, 251, 97, 30, 3, 213, 50, 66, 170, 5, 24,
        ];
        let g = generator();
        for (n, log) in half.into_iter().enumerate() {
            assert_eq!(g[n], power(log), "G{n}");
            assert_eq!(g[PARITY - n], power(log), "G{}", PARITY - n);
        }
    }

    /// The first row is given both as bits and as x^7 + x^3 + 1.
    #[test]
    fn the_known_bits_follow_their_polynomial() {
        assert!((0..7).all(known));
        assert!((7..COLUMNS).all(|n| known(n) == (known(n - 4) ^ known(n - 7))));
    }

    #[test]
    fn sixteen_wrong_bytes_are_repaired_and_more_are_told() {
        let data: Vec<u8> = (0..128).map(|n| (n * 37 + 11) as u8).collect();
        let mut sent = [0; WORD];
        sent[..128].copy_from_slice(&data);
        sent[128..].copy_from_slice(&parity(&data));
        assert_eq!(syndromes(&sent), [0; PARITY]);
        for wrong in 0..=20 {
            let mut word = sent;
            for n in 0..wrong {
                word[(n * 53 + 7) % WORD] ^= (n * 29 + 1) as u8;
            }
            if wrong <= 16 {
                assert_eq!(repair(&mut word), Some(wrong));
                assert_eq!(word, sent);
            } else {
                assert_eq!(repair(&mut word), None);
            }
        }
    }

    #[test]
    fn a_frame_survives_a_long_hole_and_scattered_errors() {
        let data = std::array::from_fn(|n| (n * 7) as u8);
        let mut levels: Vec<f32> = encode(&data)
            .iter()
            .map(|b| if *b { 1.0 } else { -1.0 })
            .collect();
        assert_eq!(levels.len(), BITS);
        assert_eq!(decode(&levels), Some((data, 0)));
        levels[1_000..1_900].fill(0.0);
        for level in levels.iter_mut().step_by(17) {
            *level = -*level;
        }
        assert_eq!(decode(&levels).unwrap().0, data);
        levels[2_000..4_000].fill(0.0);
        assert_eq!(decode(&levels), None);
    }
}
