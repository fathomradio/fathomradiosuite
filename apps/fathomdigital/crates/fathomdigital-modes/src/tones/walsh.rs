//! The code of Olivia and MT63: a character is one of 64 Walsh functions,
//! upright or upside down.

/// Values in a function.
pub(super) const BLOCK: usize = 64;

/// Whether value `time` of a character is negative, but for being upside down.
pub(super) fn negative(letter: usize, time: usize) -> bool {
    ((letter & !time) % BLOCK).count_ones() % 2 == 1
}

/// The values as a sum of Walsh functions, by the character that each is.
pub(super) fn walsh(values: &mut [f32; BLOCK]) {
    let mut half = 1;
    while half < BLOCK {
        for pair in values.chunks_exact_mut(2 * half) {
            let (a, b) = pair.split_at_mut(half);
            for (a, b) in a.iter_mut().zip(b) {
                (*a, *b) = (*a + *b, *b - *a);
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_character_is_its_own_walsh_function() {
        for letter in 0..2 * BLOCK {
            let mut values = std::array::from_fn(|time| {
                if negative(letter, time) ^ (letter >= BLOCK) {
                    -1.0
                } else {
                    1.0
                }
            });
            walsh(&mut values);
            for (n, value) in values.iter().enumerate() {
                let size = if letter >= BLOCK { -64.0 } else { 64.0 };
                let right = if n == letter % BLOCK { size } else { 0.0 };
                assert_eq!(*value, right, "{letter} {n}");
            }
        }
    }
}
