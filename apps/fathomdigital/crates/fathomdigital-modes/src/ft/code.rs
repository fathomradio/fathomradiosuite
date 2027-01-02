//! Error detection and correction: a 14 bit check sum and the (174, 91) code,
//! and for JS8 one of 12 bits and the (174, 87) code.
//!
//! The decoder tries belief propagation first and then ordered statistics,
//! both as described in Lin and Costello, "Error Control Coding", which the
//! QEX article names for them.

use super::message::MESSAGE_BITS;
use super::{tables, tables87};

/// Bits of a code word.
pub(super) const CODE_BITS: usize = 174;
const CRC_BITS: u32 = 14;
const CRC_POLYNOMIAL: u32 = 0x6757;
/// The check sum of JS8, without its highest bit.
const CRC12_POLYNOMIAL: u32 = 0xC06;
/// Turned in it, so that an old FT8 is no JS8.
const CRC12_CHANGE: u32 = 42;

/// Which code and check sum a mode has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Code {
    /// 77 bits and a check sum of 14, then the parity bits.
    #[default]
    Ft,
    /// The parity bits, then 75 bits and a check sum of 12.
    Js8,
}

impl Code {
    /// Message and check sum.
    const fn data_bits(self) -> usize {
        match self {
            Self::Ft => 91,
            Self::Js8 => 87,
        }
    }

    const fn checks(self) -> usize {
        CODE_BITS - self.data_bits()
    }

    fn checks_of_bit(self) -> &'static [[u8; 3]; CODE_BITS] {
        match self {
            Self::Ft => &tables::CHECKS_OF_BIT,
            Self::Js8 => &tables87::CHECKS_OF_BIT,
        }
    }

    /// Message and check sum as one number.
    fn with_sum(self, message: u128) -> u128 {
        match self {
            Self::Ft => message << CRC_BITS | u128::from(crc14(message)),
            Self::Js8 => message << 12 | u128::from(crc12(message)),
        }
    }

    fn word(self, data: u128) -> [bool; CODE_BITS] {
        let bits = self.data_bits();
        let bit = |at: usize| data >> (bits - 1 - at) & 1 == 1;
        let odd = |row: u128| (data & row).count_ones() % 2 == 1;
        std::array::from_fn(|at| match self {
            Self::Ft if at < bits => bit(at),
            Self::Ft => odd(tables::GENERATOR[at - bits]),
            Self::Js8 if at < self.checks() => odd(tables87::GENERATOR[at]),
            Self::Js8 => bit(at - self.checks()),
        })
    }

    /// The code word of a message, first bit first.
    pub(super) fn encode(self, message: u128) -> [bool; CODE_BITS] {
        self.word(self.with_sum(message))
    }

    /// The message in a code word whose check sum is right.
    fn message_of(self, word: &[bool; CODE_BITS]) -> Option<u128> {
        let (data, sum_bits) = match self {
            Self::Ft => (&word[..self.data_bits()], CRC_BITS),
            Self::Js8 => (&word[self.checks()..], 12),
        };
        let data = data.iter().fold(0u128, |n, &bit| n << 1 | u128::from(bit));
        let message = data >> sum_bits;
        (message != 0 && self.with_sum(message) == data).then_some(message)
    }
}

/// Check sum of the 75 bits of a JS8 frame, and of one zero that makes them
/// whole bytes with the sum. The register takes the bits in at its low end.
fn crc12(frame: u128) -> u32 {
    let mut rest = 0;
    for at in (0..88).rev() {
        let bit = (frame << 13 >> at & 1) as u32;
        let top = rest >> 11 & 1;
        rest = (rest << 1 | bit) & 0xFFF;
        if top == 1 {
            rest ^= CRC12_POLYNOMIAL;
        }
    }
    rest ^ CRC12_CHANGE
}

/// Rounds of belief propagation.
const ROUNDS: usize = 30;

/// Check sum over the message and five zeros.
pub(super) fn crc14(message: u128) -> u32 {
    let mut rest = 0;
    for at in (0..MESSAGE_BITS + 5).rev() {
        let bit = if at >= 5 {
            (message >> (at - 5) & 1) as u32
        } else {
            0
        };
        let top = rest >> (CRC_BITS - 1) & 1;
        rest = (rest << 1) & ((1 << CRC_BITS) - 1);
        if top ^ bit == 1 {
            rest ^= CRC_POLYNOMIAL & ((1 << CRC_BITS) - 1);
        }
    }
    rest
}

/// How a message was recovered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Corrected {
    pub message: u128,
    /// Found by ordered statistics rather than by belief propagation.
    pub guessed: bool,
}

/// Tables shared by all decoding.
pub(super) struct Decoder {
    code: Code,
    /// Bits of each parity check, and which of the bit's three checks it is.
    checks: Vec<Vec<(usize, usize)>>,
    /// The code words of the single data bits.
    rows: Vec<[u64; 3]>,
}

impl Decoder {
    pub(super) fn new(code: Code) -> Self {
        let mut checks = vec![Vec::new(); code.checks()];
        for (bit, of_bit) in code.checks_of_bit().iter().enumerate() {
            for (nth, &check) in of_bit.iter().enumerate() {
                checks[usize::from(check)].push((bit, nth));
            }
        }
        let bits = code.data_bits();
        let rows = (0..bits)
            .map(|at| packed(&code.word(1 << (bits - 1 - at)), |bit| bit))
            .collect();
        Self { code, checks, rows }
    }
}

/// The bits of `word` in the order `place` gives, 64 to a number.
fn packed(word: &[bool; CODE_BITS], place: impl Fn(usize) -> usize) -> [u64; 3] {
    let mut out = [0; 3];
    for at in 0..CODE_BITS {
        out[at / 64] |= u64::from(word[place(at)]) << (at % 64);
    }
    out
}

impl Decoder {
    /// Belief propagation. `soft` is positive for a 1 and larger the surer.
    /// Also gives what is believed after the last round.
    pub(super) fn propagate(
        &self,
        soft: &[f32; CODE_BITS],
    ) -> (Option<Corrected>, [f32; CODE_BITS]) {
        let mut from_check = [[0.0f32; 3]; CODE_BITS];
        let mut belief = *soft;
        let (mut fewest, mut stuck) = (self.checks.len(), 0);
        for round in 0..=ROUNDS {
            let word = belief.map(|b| b > 0.0);
            let odd = |check: &&Vec<(usize, usize)>| {
                check.iter().filter(|(bit, _)| word[*bit]).count() % 2 == 1
            };
            let failed = self.checks.iter().filter(odd).count();
            if failed == 0 {
                let found = self.code.message_of(&word).map(|message| Corrected {
                    message,
                    guessed: false,
                });
                return (found, belief);
            }
            // Words that will come right get closer every few rounds.
            stuck = if failed < fewest { 0 } else { stuck + 1 };
            fewest = fewest.min(failed);
            if round == ROUNDS || stuck > 4 && round > 8 && failed > 15 {
                break;
            }
            for check in &self.checks {
                // Taken with the sign turned, so that an even check is a plain product.
                let mut tanh = [0.0f32; 8];
                for (slot, &(bit, nth)) in tanh.iter_mut().zip(check) {
                    *slot = tanh_near(-0.5 * (belief[bit] - from_check[bit][nth]));
                }
                for (at, &(bit, nth)) in check.iter().enumerate() {
                    let others: f32 = (0..check.len())
                        .filter(|&n| n != at)
                        .map(|n| tanh[n])
                        .product();
                    let new = -2.0 * others.clamp(-0.999_999, 0.999_999).atanh();
                    belief[bit] += new - from_check[bit][nth];
                    from_check[bit][nth] = new;
                }
            }
        }
        (None, belief)
    }

    /// Ordered statistics: re-encode from the 91 or 87 surest independent bits, with
    /// up to `flips` of them changed, and keep the word closest to `soft`.
    pub(super) fn closest(&self, soft: &[f32; CODE_BITS], flips: usize) -> Option<Corrected> {
        let mut order: [usize; CODE_BITS] = std::array::from_fn(|n| n);
        order.sort_by(|&a, &b| soft[b].abs().total_cmp(&soft[a].abs()));
        let mut place = [0; CODE_BITS];
        for (at, &bit) in order.iter().enumerate() {
            place[bit] = at;
        }
        let mut rows: Vec<[u64; 3]> = self.rows.iter().map(|row| moved(row, &place)).collect();
        let data_bits = self.code.data_bits();
        let mut sure = Vec::with_capacity(data_bits);
        for column in 0..CODE_BITS {
            let has = |row: &[u64; 3]| row[column / 64] >> (column % 64) & 1 == 1;
            let done = sure.len();
            let Some(pivot) = (done..data_bits).find(|&n| has(&rows[n])) else {
                continue;
            };
            rows.swap(done, pivot);
            let with = rows[done];
            for (n, row) in rows.iter_mut().enumerate() {
                if n != done && has(row) {
                    add(row, &with);
                }
            }
            sure.push(column);
            if sure.len() == data_bits {
                break;
            }
        }
        if sure.len() < data_bits {
            return None;
        }
        let hard = packed(&soft.map(|s| s > 0.0), |at| order[at]);
        let mut word = [0; 3];
        for (row, &column) in rows.iter().zip(&sure) {
            if hard[column / 64] >> (column % 64) & 1 == 1 {
                add(&mut word, row);
            }
        }
        // The sure bits are right as they are, so only the others can cost.
        let mut mask = [u64::MAX; 3];
        for &column in &sure {
            mask[column / 64] &= !(1 << (column % 64));
        }
        let sureness = order.map(|bit| soft[bit].abs());
        let cost = Cost::new(&sureness);
        let mut wrong = word;
        add(&mut wrong, &hard);
        // The least sure first: they are the likely ones to be wrong.
        let flipped: Vec<Row> = rows
            .iter()
            .zip(&sure)
            .rev()
            .map(|(row, &column)| Row {
                all: *row,
                rest: std::array::from_fn(|n| row[n] & mask[n]),
                price: sureness[column],
            })
            .collect();
        let start = Row {
            all: [0; 3],
            rest: wrong,
            price: 0.0,
        };
        let mut best = (cost.of(&wrong), [0; 3]);
        try_flips(&flipped, &cost, &start, flips, &mut best);
        add(&mut word, &best.1);
        let word = std::array::from_fn(|bit| word[place[bit] / 64] >> (place[bit] % 64) & 1 == 1);
        self.code.message_of(&word).map(|message| Corrected {
            message,
            guessed: true,
        })
    }
}

/// What changing one of the sure bits, or several, does.
struct Row {
    /// Every bit that changes.
    all: [u64; 3],
    /// Those of them that are not sure bits.
    rest: [u64; 3],
    /// How sure the changed bits were.
    price: f32,
}

/// Hyperbolic tangent to about 2 %, which is enough here and much faster.
fn tanh_near(x: f32) -> f32 {
    let x = x.clamp(-4.97, 4.97);
    let y = x * x;
    x * (945.0 + y * (105.0 + y)) / (945.0 + y * (420.0 + y * 15.0))
}

fn moved(row: &[u64; 3], place: &[usize; CODE_BITS]) -> [u64; 3] {
    let mut out = [0; 3];
    for (word, &bits) in row.iter().enumerate() {
        let mut bits = bits;
        while bits != 0 {
            let to = place[word * 64 + bits.trailing_zeros() as usize];
            out[to / 64] |= 1 << (to % 64);
            bits &= bits - 1;
        }
    }
    out
}

fn add(to: &mut [u64; 3], row: &[u64; 3]) {
    for (to, row) in to.iter_mut().zip(row) {
        *to ^= row;
    }
}

fn try_flips(rows: &[Row], cost: &Cost, from: &Row, left: usize, best: &mut (f32, [u64; 3])) {
    for (n, row) in rows.iter().enumerate() {
        let mut next = Row {
            all: from.all,
            rest: from.rest,
            price: from.price + row.price,
        };
        // Those that follow are surer still.
        if next.price >= best.0 {
            break;
        }
        add(&mut next.all, &row.all);
        add(&mut next.rest, &row.rest);
        let now = next.price + cost.of(&next.rest);
        if now < best.0 {
            *best = (now, next.all);
        }
        if left > 1 {
            try_flips(&rows[n + 1..], cost, &next, left - 1, best);
        }
    }
}

/// Sums the sureness of the bits that are wrong, a byte at a time.
struct Cost(Vec<[f32; 256]>);

impl Cost {
    fn new(sureness: &[f32; CODE_BITS]) -> Self {
        let table = |bytes: &[f32]| {
            let mut sums = [0.0f32; 256];
            for n in 1..256usize {
                let low = n.trailing_zeros() as usize;
                sums[n] = sums[n & (n - 1)] + bytes.get(low).unwrap_or(&0.0);
            }
            sums
        };
        Self(sureness.chunks(8).map(table).collect())
    }

    fn of(&self, wrong: &[u64; 3]) -> f32 {
        let bytes = wrong.iter().flat_map(|word| word.to_le_bytes());
        self.0
            .iter()
            .zip(bytes)
            .map(|(t, b)| t[usize::from(b)])
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str =
        "00000000000000000000000000100000010011011111110011011100100010100001010000001";

    fn example() -> u128 {
        u128::from_str_radix(EXAMPLE, 2).unwrap()
    }

    fn soft(word: &[bool; CODE_BITS]) -> [f32; CODE_BITS] {
        word.map(|bit| if bit { 4.0 } else { -4.0 })
    }

    #[test]
    fn the_check_sum_matches_the_published_program() {
        assert_eq!(crc14(example()), 0b01_0101_0111_1001);
    }

    #[test]
    fn the_two_published_matrices_belong_together() {
        for code in [Code::Ft, Code::Js8] {
            let decoder = Decoder::new(code);
            for at in 0..code.data_bits() {
                let word = code.word(1 << at);
                for check in &decoder.checks {
                    assert_eq!(check.iter().filter(|(bit, _)| word[*bit]).count() % 2, 0);
                }
            }
            assert!(decoder.checks.iter().all(|c| (5..=7).contains(&c.len())));
        }
    }

    #[test]
    fn wrong_bits_are_put_right() {
        for (code, message) in [(Code::Ft, example()), (Code::Js8, example() >> 2)] {
            let decoder = Decoder::new(code);
            let mut heard = soft(&code.encode(message));
            for at in (3..CODE_BITS).step_by(17) {
                heard[at] = -heard[at] / 4.0;
            }
            let found = decoder.propagate(&heard).0.unwrap();
            assert_eq!((found.message, found.guessed), (message, false));
            let found = decoder.closest(&heard, 1).unwrap();
            assert_eq!((found.message, found.guessed), (message, true));
        }
    }

    #[test]
    fn a_word_with_a_wrong_check_sum_or_of_zeros_is_refused() {
        let decoder = Decoder::new(Code::Ft);
        let word = Code::Ft.word(example() << CRC_BITS | 1);
        assert_eq!(decoder.propagate(&soft(&word)).0, None);
        assert_eq!(decoder.propagate(&[-4.0; CODE_BITS]).0, None);
        assert_eq!(decoder.closest(&[-4.0; CODE_BITS], 1), None);
    }
}
