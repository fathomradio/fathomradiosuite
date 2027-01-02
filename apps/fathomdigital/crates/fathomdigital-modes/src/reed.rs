//! The Reed-Solomon code of 255 bytes with 32 for checking, or fewer with the
//! first ones left out. From "Proposed Coded AO-40 Telemetry Format", version
//! 1.2, by Phil Karn, KA9Q.

pub const PARITY: usize = 32;
/// The generator's roots are the powers 11 times 112 to 143 of the field's
/// element 2.
const STRIDE: usize = 11;
const FIRST: usize = 112;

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
pub fn parity(data: &[u8]) -> [u8; PARITY] {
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

fn syndromes(word: &[u8]) -> [u8; PARITY] {
    std::array::from_fn(|j| {
        let root = power(STRIDE * (FIRST + j));
        word.iter().fold(0, |sum, byte| times(sum, root) ^ byte)
    })
}

/// Repair up to 16 bytes of at most 255. Says how many were wrong, or nothing when there
/// were too many.
pub fn repair(word: &mut [u8]) -> Option<usize> {
    let word_len = word.len();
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
        let place = STRIDE * (word_len - 1 - at) % 255;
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

    #[test]
    fn sixteen_wrong_bytes_are_repaired_and_more_are_told() {
        let data: Vec<u8> = (0..128).map(|n| (n * 37 + 11) as u8).collect();
        let mut sent = [0; 160];
        sent[..128].copy_from_slice(&data);
        sent[128..].copy_from_slice(&parity(&data));
        assert_eq!(syndromes(&sent), [0; PARITY]);
        for wrong in 0..=20 {
            let mut word = sent;
            for n in 0..wrong {
                word[(n * 53 + 7) % 160] ^= (n * 29 + 1) as u8;
            }
            if wrong <= 16 {
                assert_eq!(repair(&mut word), Some(wrong));
                assert_eq!(word, sent);
            } else {
                assert_eq!(repair(&mut word), None);
            }
        }
    }
}
