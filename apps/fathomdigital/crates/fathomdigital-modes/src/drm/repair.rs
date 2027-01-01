//! Files with parts to spare, whose names end in `.rs1` to `.rs4`. Blocks of
//! 255 bytes are spread over the whole file, so parts that are missing can be
//! worked out from the others.

use std::collections::BTreeMap;

const BLOCK: usize = 255;
/// Before the file: bytes left over, number of blocks, its ending and a zero.
const HEAD: usize = 7;

/// How many of the 255 bytes are the file's, for a name.
pub(super) fn kind(name: &str) -> Option<usize> {
    let ending = name.get(name.len().checked_sub(4)?..)?.to_ascii_lowercase();
    match &ending[..] {
        ".rs1" => Some(224),
        ".rs2" => Some(192),
        ".rs3" => Some(160),
        ".rs4" => Some(128),
        _ => None,
    }
}

/// The field with x^8 + x^4 + x^3 + x^2 + 1, twice as long to save a modulo.
const POWER: [u8; 510] = {
    let mut power = [0; 510];
    let (mut n, mut x) = (0, 1u16);
    while n < 510 {
        power[n] = x as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11D;
        }
        n += 1;
    }
    power
};
const LOG: [u8; 256] = {
    let mut log = [0; 256];
    let mut n = 0;
    while n < 255 {
        log[POWER[n] as usize] = n as u8;
        n += 1;
    }
    log
};

fn times(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        POWER[usize::from(LOG[usize::from(a)]) + usize::from(LOG[usize::from(b)])]
    }
}

/// The value of a polynomial, lowest power first, at a power of 2.
fn value(polynomial: &[u8], power: usize) -> u8 {
    let x = POWER[power % 255];
    polynomial.iter().rev().fold(0, |sum, c| times(sum, x) ^ c)
}

/// Work out the bytes at `gone`. False when there are too many, or when the
/// others do not fit together.
fn fill(block: &mut [u8], gone: &[usize], kept: usize) -> bool {
    let spare = BLOCK - kept;
    if gone.len() > spare {
        return false;
    }
    gone.iter().for_each(|at| block[*at] = 0);
    let sums: Vec<u8> = (1..=spare).map(|root| value(block, root)).collect();
    let mut locator = vec![1u8];
    for at in gone {
        locator.push(0);
        for n in (1..locator.len()).rev() {
            locator[n] ^= times(locator[n - 1], POWER[*at]);
        }
    }
    let product: Vec<u8> = (0..spare)
        .map(|n| {
            let terms = locator.iter().enumerate().take(n + 1);
            terms.fold(0, |sum, (k, l)| sum ^ times(*l, sums[n - k]))
        })
        .collect();
    let slope: Vec<u8> = (1..locator.len())
        .map(|n| if n % 2 == 1 { locator[n] } else { 0 })
        .collect();
    for at in gone {
        let (top, bottom) = (value(&product, 255 - at), value(&slope, 255 - at));
        let under = POWER[255 - usize::from(LOG[usize::from(bottom)])];
        block[*at] = times(top, under);
    }
    (1..=spare).all(|root| value(block, root) == 0)
}

/// The ending of the file and the file, from some of its `of` parts.
pub(super) fn repair(
    parts: &BTreeMap<usize, Vec<u8>>,
    of: usize,
    kept: usize,
) -> Option<(String, Vec<u8>)> {
    let size = parts
        .iter()
        .find(|(n, _)| **n + 1 < of)
        .or(parts.iter().next())?
        .1
        .len();
    // Without the last part the length is only known to a block.
    let whole = (of - 1) * size + parts.get(&(of - 1))?.len();
    let count = whole.div_ceil(BLOCK);
    // With fewer there is no use in trying.
    let held: usize = parts.values().map(Vec::len).sum();
    if count == 0 || held / count < kept {
        return None;
    }
    let mut bytes = vec![None; count * BLOCK];
    for (n, part) in parts {
        for (to, byte) in bytes.iter_mut().skip(n * size).zip(part) {
            *to = Some(*byte);
        }
    }
    let mut out = Vec::new();
    for n in 0..count {
        let held: Vec<Option<u8>> = bytes.iter().skip(n).step_by(count).copied().collect();
        let gone: Vec<usize> = (0..BLOCK).filter(|at| held[*at].is_none()).collect();
        let mut block: Vec<u8> = held.iter().map(|b| b.unwrap_or(0)).collect();
        if !fill(&mut block, &gone, kept) {
            return None;
        }
        out.extend(&block[..kept]);
    }
    let blocks = usize::from(out[1]) | usize::from(out[2]) << 8;
    let ending = &out[3..6];
    let ending: String = ending
        .iter()
        .map(|b| char::from(*b))
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    if blocks != count || ending.is_empty() {
        return None;
    }
    let length = (count * kept).checked_sub(usize::from(out[0]))?;
    let file = out[HEAD..].iter().copied().take(length).collect();
    Some((ending, file))
}

/// A file with parts to spare of kind 1 to 4, and its name, which gets the
/// ending of the kind.
pub(super) fn protect(name: &str, file: &[u8], number: u8) -> Option<(String, Vec<u8>)> {
    let kept = kind(&format!(".rs{number}"))?;
    let (stem, ending) = name.rsplit_once('.')?;
    let count = (file.len() + HEAD).div_ceil(kept);
    let mut bytes = vec![(kept - file.len() % kept) as u8];
    bytes.extend((u16::try_from(count).ok()?).to_le_bytes());
    let ending = ending.bytes().chain([0; 3]).take(3);
    bytes.extend(ending);
    bytes.push(0);
    bytes.extend(file);
    bytes.resize(count * kept, 0);
    let mut out = vec![0; count * BLOCK];
    let spare: Vec<usize> = (kept..BLOCK).collect();
    for (n, block) in bytes.chunks(kept).enumerate() {
        let mut block = block.to_vec();
        block.resize(BLOCK, 0);
        fill(&mut block, &spare, kept);
        for (to, byte) in out.iter_mut().skip(n).step_by(count).zip(block) {
            *to = byte;
        }
    }
    Some((format!("{stem}.rs{number}"), out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_whole_again_with_parts_missing() {
        let file: Vec<u8> = (0..5_000u32).map(|n| ((n * n) >> 3) as u8).collect();
        for kind in 1..=4 {
            let (name, sent) = protect("a picture.jpg", &file, kind).unwrap();
            assert_eq!(name, format!("a picture.rs{kind}"));
            let kept = super::kind(&name).unwrap();
            let parts: BTreeMap<usize, Vec<u8>> =
                sent.chunks(110).map(<[u8]>::to_vec).enumerate().collect();
            let of = parts.len();
            let less = |gone: usize| {
                let mut parts = parts.clone();
                (0..gone).for_each(|n| drop(parts.remove(&(n * 7 % (of - 1)))));
                repair(&parts, of, kept)
            };
            for gone in [0, 1, of * (BLOCK - kept) / BLOCK - 1] {
                let (ending, data) = less(gone).unwrap();
                assert_eq!((&ending[..], &data[..file.len()]), ("jpg", &file[..]));
            }
            assert!(less(of * (BLOCK - kept) / BLOCK + 2).is_none());
        }
    }
}
