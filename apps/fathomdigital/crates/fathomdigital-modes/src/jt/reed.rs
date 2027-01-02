//! The Reed-Solomon code of JT65: 12 symbols of six bits become 63, and any
//! two such words differ in at least 52 places.
//!
//! The paper names the code but not its polynomial, the roots of its generator
//! or the place of the message in it. The three messages it prints leave one
//! possibility: x⁶ + x + 1, the roots from α³ to α⁵³, and the message in the
//! highest places.

use std::sync::OnceLock;

/// Symbols of a word, and of the message in it.
pub const WORD: usize = 63;
pub const MESSAGE: usize = 12;
/// Symbols that are added.
const ADDED: usize = WORD - MESSAGE;
const FIRST_ROOT: usize = 3;

struct Field {
    /// Powers of α, twice, so that two logarithms can be added.
    power: [u8; 2 * WORD],
    log: [u8; 64],
    /// Every product. This is where the time goes.
    products: [[u8; 64]; 64],
}

fn field() -> &'static Field {
    static FIELD: OnceLock<Field> = OnceLock::new();
    FIELD.get_or_init(|| {
        let mut field = Field {
            power: [0; 2 * WORD],
            log: [0; 64],
            products: [[0; 64]; 64],
        };
        let mut x = 1u8;
        for n in 0..WORD {
            field.power[n] = x;
            field.power[n + WORD] = x;
            field.log[usize::from(x)] = n as u8;
            x <<= 1;
            if x & 64 != 0 {
                x ^= 0x43;
            }
        }
        for a in 1..64 {
            for b in 1..64 {
                let log = usize::from(field.log[a]) + usize::from(field.log[b]);
                field.products[a][b] = field.power[log];
            }
        }
        field
    })
}

impl Field {
    fn times(&self, a: u8, b: u8) -> u8 {
        self.products[usize::from(a & 63)][usize::from(b & 63)]
    }

    /// `a` times a power of α below 63.
    fn raised(&self, a: u8, by: usize) -> u8 {
        self.times(self.power[by], a)
    }
}

/// The word for a message, whose first symbol comes at place 51.
#[must_use]
pub fn encode(message: &[u8; MESSAGE]) -> [u8; WORD] {
    let f = field();
    // The generator, the highest term left out, which is 1.
    static GENERATOR: OnceLock<[u8; ADDED]> = OnceLock::new();
    let generator = GENERATOR.get_or_init(|| {
        let mut all = [0u8; ADDED + 1];
        all[0] = 1;
        for n in 0..ADDED {
            for at in (0..=n + 1).rev() {
                let lower = if at > 0 { all[at - 1] } else { 0 };
                all[at] = lower ^ f.raised(all[at], FIRST_ROOT + n);
            }
        }
        std::array::from_fn(|at| all[at])
    });
    let mut rest = [0u8; ADDED];
    for &symbol in message.iter().rev() {
        let top = symbol ^ rest[ADDED - 1];
        for at in (0..ADDED).rev() {
            let lower = if at > 0 { rest[at - 1] } else { 0 };
            rest[at] = lower ^ f.times(top, generator[at]);
        }
    }
    let mut word = [0; WORD];
    word[..ADDED].copy_from_slice(&rest);
    word[ADDED..].copy_from_slice(message);
    word
}

/// What is left of a word at each root. All zero for a word of the code.
#[must_use]
pub fn check(word: &[u8; WORD]) -> [u8; ADDED] {
    let f = field();
    std::array::from_fn(|n| {
        let root = FIRST_ROOT + n;
        word.iter()
            .rev()
            .fold(0, |all, &symbol| f.raised(all, root) ^ symbol)
    })
}

/// The word of the code that differs from `word` in the places `missing` and
/// in few enough others: twice as many and the missing ones are at most 51.
/// `checks` is what [`check`] gives for the word.
#[must_use]
pub fn correct(word: &[u8; WORD], checks: &[u8; ADDED], missing: &[usize]) -> Option<[u8; WORD]> {
    let f = field();
    if missing.len() > ADDED {
        return None;
    }
    // Berlekamp and Massey, starting from the places that are known.
    let mut locator = [0u8; ADDED + 1];
    locator[0] = 1;
    for (n, &place) in missing.iter().enumerate() {
        let products = &f.products[usize::from(f.power[place])];
        for at in (1..=n + 1).rev() {
            locator[at] ^= products[usize::from(locator[at - 1] & 63)];
        }
    }
    let mut before = locator;
    let mut size = missing.len();
    for n in missing.len()..ADDED {
        let off = (0..=size.min(n)).fold(0, |all, at| all ^ f.times(locator[at], checks[n - at]));
        // The one before moves up by one place each time.
        before.copy_within(0..ADDED, 1);
        before[0] = 0;
        if off == 0 {
            continue;
        }
        let was = locator;
        for (slot, &b) in locator.iter_mut().zip(&before) {
            *slot ^= f.times(off, b);
        }
        if 2 * size <= n + missing.len() {
            size = n + 1 + missing.len() - size;
            let inverse = (WORD - usize::from(f.log[usize::from(off)])) % WORD;
            before = was.map(|a| f.raised(a, inverse));
        }
    }
    let size = locator.iter().rposition(|&term| term != 0)?;
    if 2 * size > ADDED + missing.len() {
        return None;
    }
    // The locator has a root at each missing place. All others have to be at
    // places of the word, too, which is almost never so by chance.
    let mut given = [false; WORD];
    for &place in missing {
        given[place] = true;
    }
    let mut others = size.checked_sub(missing.len())?;
    let mut left = WORD - missing.len();
    for place in (0..WORD).filter(|&place| !given[place]) {
        if others == 0 {
            break;
        }
        if others > left {
            return None;
        }
        left -= 1;
        let inverse = (WORD - place) % WORD;
        let products = &f.products[usize::from(f.power[inverse])];
        let terms = locator[..=size].iter().rev();
        let sum = terms.fold(0, |all, &term| products[usize::from(all & 63)] ^ term);
        others -= usize::from(sum == 0);
    }
    if others > 0 {
        return None;
    }
    // Forney's rule needs the product of the locator and the checks.
    let mut product = [0u8; ADDED];
    for (n, slot) in product.iter_mut().enumerate().take(size + 1) {
        *slot = (0..=n).fold(0, |all, at| all ^ f.times(locator[at], checks[n - at]));
    }
    let mut out = *word;
    let mut roots = 0;
    for (place, symbol) in out.iter_mut().enumerate() {
        let inverse = (WORD - place) % WORD;
        let at = |terms: &[u8]| {
            terms
                .iter()
                .rev()
                .fold(0, |all, &term| f.raised(all, inverse) ^ term)
        };
        if at(&locator[..=size]) != 0 {
            continue;
        }
        roots += 1;
        // The derivative keeps the odd terms, one place down.
        let mut slope = 0;
        for n in (1..=size).step_by(2) {
            slope ^= f.raised(locator[n], inverse * (n - 1) % WORD);
        }
        if slope == 0 {
            return None;
        }
        let over = (WORD - usize::from(f.log[usize::from(slope)])) % WORD;
        let value = f.raised(at(&product[..=size.min(ADDED - 1)]), over);
        // A place to the power of one less the first root.
        *symbol ^= f.raised(value, inverse * (FIRST_ROOT - 1) % WORD);
    }
    (roots == size && check(&out).iter().all(|&left| left == 0)).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(seed: u32) -> [u8; MESSAGE] {
        std::array::from_fn(|n| {
            (seed.wrapping_mul(2_654_435_761 + n as u32 * 977) >> 20) as u8 & 63
        })
    }

    #[test]
    fn errors_and_missing_symbols_are_corrected() {
        for (missing, wrong) in [(0, 0), (0, 25), (51, 0), (41, 5), (30, 10), (1, 25)] {
            for seed in 1..40u32 {
                let sent = encode(&message(seed));
                assert_eq!(check(&sent), [0; ADDED]);
                let mut heard = sent;
                // 20 has no common part with 63, so no place comes twice.
                let places: Vec<usize> = (0..missing + wrong)
                    .map(|n| (n * 20 + seed as usize) % WORD)
                    .collect();
                for (n, &place) in places.iter().enumerate() {
                    heard[place] ^= if n < missing {
                        n as u8 & 63
                    } else {
                        1 + n as u8
                    };
                }
                let read = correct(&heard, &check(&heard), &places[..missing]);
                assert_eq!(read, Some(sent), "{missing} missing, {wrong} wrong");
            }
        }
    }

    #[test]
    fn too_many_errors_are_not_made_into_the_message() {
        for seed in 1..40u32 {
            let sent = encode(&message(seed));
            let mut heard = sent;
            for symbol in &mut heard[..30] {
                *symbol ^= 1 + (seed & 31) as u8;
            }
            assert_ne!(correct(&heard, &check(&heard), &[]), Some(sent));
        }
        assert_eq!(correct(&[0; WORD], &[0; ADDED], &[1; 52]), None);
    }
}
