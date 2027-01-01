//! Scrambling, error correction, interleaving and the points that the bits
//! become.

use fathomdigital_dsp::Complex32;

/// The newest bit is the lowest one.
const PARITIES: [u8; 4] = [0o155, 0o117, 0o123, 0o155];
const TAIL: usize = 6;
const STATES: usize = 1 << TAIL;

/// Which of the four parity bits are sent, as a mask, for each bit in turn.
/// Bits in, bits out, and the masks.
type Rate = (usize, usize, &'static [u8]);
const RATES: [Rate; 13] = [
    (1, 4, &[15]),
    (3, 10, &[15, 7, 7]),
    (1, 3, &[7]),
    (4, 11, &[7, 7, 7, 3]),
    (1, 2, &[3]),
    (4, 7, &[3, 5, 3, 1]),
    (3, 5, &[3, 1, 3]),
    (2, 3, &[3, 1]),
    (8, 11, &[3, 1, 1, 3, 1, 1, 3, 1]),
    (3, 4, &[3, 1, 1]),
    (4, 5, &[3, 1, 1, 1]),
    (7, 8, &[3, 1, 1, 1, 1, 1, 1]),
    (8, 9, &[3, 1, 1, 1, 1, 1, 1, 1]),
];
/// The same for the six bits that end a block, by how many bits are left over.
const TAILS: [[u8; TAIL]; 12] = [
    [3, 3, 3, 3, 3, 3],
    [7, 3, 3, 3, 3, 3],
    [7, 3, 3, 7, 3, 3],
    [7, 7, 3, 7, 3, 3],
    [7, 7, 3, 7, 7, 3],
    [7, 7, 7, 7, 7, 3],
    [7, 7, 7, 7, 7, 7],
    [15, 7, 7, 7, 7, 7],
    [15, 7, 7, 15, 7, 7],
    [15, 15, 7, 15, 7, 7],
    [15, 15, 7, 15, 7, 15],
    [15, 15, 15, 15, 7, 15],
];

/// How many points a cell can be at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Points {
    Four,
    Sixteen,
    SixtyFour,
}

impl Points {
    #[must_use]
    pub fn count(self) -> usize {
        match self {
            Self::Four => 4,
            Self::Sixteen => 16,
            Self::SixtyFour => 64,
        }
    }

    /// Where a cell can be on either axis, by its bits with level 0 highest.
    fn axis(self) -> &'static [f32] {
        const R2: f32 = std::f32::consts::FRAC_1_SQRT_2;
        const R10: f32 = 0.316_227_77;
        const R42: f32 = 0.154_303_35;
        match self {
            Self::Four => &[R2, -R2],
            Self::Sixteen => &[3.0 * R10, -R10, R10, -3.0 * R10],
            Self::SixtyFour => &[
                7.0 * R42,
                -R42,
                3.0 * R42,
                -5.0 * R42,
                5.0 * R42,
                -3.0 * R42,
                R42,
                -7.0 * R42,
            ],
        }
    }
}

/// The order in which values are taken, for blocks of `len`.
pub(super) fn order(len: usize, factor: usize) -> Vec<usize> {
    let size = len.next_power_of_two();
    let size = if size == len { 2 * size } else { size };
    let mut all = vec![0];
    let mut at = 0;
    while all.len() < len {
        at = (factor * at + size / 4 - 1) % size;
        if at < len {
            all.push(at);
        }
    }
    all
}

/// Make the bits look random, or undo it.
pub(super) fn scramble(bits: &mut [bool]) {
    let mut register = 0x1FFu32;
    for bit in bits {
        let next = ((register >> 4) ^ (register >> 8)) & 1;
        register = register << 1 | next;
        *bit ^= next == 1;
    }
}

struct Level {
    /// Bits in.
    len: usize,
    /// Which parity bits are sent for each bit, the tail included.
    masks: Vec<u8>,
    order: Option<Vec<usize>>,
}

/// The code of a block that fills `cells` cells.
pub(super) struct Code {
    points: Points,
    cells: usize,
    levels: Vec<Level>,
}

impl Code {
    /// The code for the data of a frame.
    pub fn data(points: Points, strong: bool, cells: usize) -> Self {
        let rates: &[usize] = match (points, strong) {
            (Points::Four, _) => &[6],
            (Points::Sixteen, true) => &[2, 7],
            (Points::Sixteen, false) => &[4, 9],
            (Points::SixtyFour, true) => &[0, 4, 9],
            (Points::SixtyFour, false) => &[2, 7, 10],
        };
        let factors: &[usize] = match points {
            Points::Four => &[21],
            Points::Sixteen => &[13, 21],
            Points::SixtyFour => &[0, 13, 21],
        };
        let level = |(rate, factor): (&usize, &usize)| {
            let (bits, out, masks) = RATES[*rate];
            let room = 2 * cells - 2 * TAIL;
            let len = bits * (room / out);
            let tail = TAILS[room % out];
            let masks = masks.iter().copied().cycle().take(len).chain(tail);
            Level {
                len,
                masks: masks.collect(),
                order: (*factor > 0).then(|| order(2 * cells, *factor)),
            }
        };
        Self {
            points,
            cells,
            levels: rates.iter().zip(factors).map(level).collect(),
        }
    }

    /// The code of the 48 bits that describe a frame.
    pub fn description() -> Self {
        let masks = RATES[6].2.iter().copied().cycle().take(48 + TAIL);
        Self {
            points: Points::Four,
            cells: super::grid::FAC_CELLS,
            levels: vec![Level {
                len: 48,
                masks: masks.collect(),
                order: Some(order(2 * super::grid::FAC_CELLS, 21)),
            }],
        }
    }

    /// Bits in a block.
    pub fn bits(&self) -> usize {
        self.levels.iter().map(|l| l.len).sum()
    }

    pub fn encode(&self, bits: &[bool]) -> Vec<Complex32> {
        let mut bits = bits.to_vec();
        scramble(&mut bits);
        let mut rest = &bits[..];
        let mut index = vec![0; 2 * self.cells];
        for level in &self.levels {
            let (now, later) = rest.split_at(level.len);
            rest = later;
            for (at, bit) in index.iter_mut().zip(level.send(now)) {
                *at = *at << 1 | usize::from(bit);
            }
        }
        let axis = self.points.axis();
        let pairs = index.chunks(2);
        pairs
            .map(|i| Complex32::new(axis[i[0]], axis[i[1]]))
            .collect()
    }

    /// The bits that `cells` most likely hold. Each has its weight, which is
    /// higher the surer it is.
    pub fn decode(&self, cells: &[(Complex32, f32)]) -> Vec<bool> {
        let values: Vec<(f32, f32)> = cells
            .iter()
            .flat_map(|(c, w)| [(c.re, *w), (c.im, *w)])
            .collect();
        let axis = self.points.axis();
        let count = self.levels.len();
        let mut known: Vec<Option<Vec<bool>>> = vec![None; count];
        let mut read: Vec<Vec<bool>> = vec![Vec::new(); count];
        // Each level is surer once the others are known.
        let rounds = if count == 1 { 1 } else { 3 };
        for _ in 0..rounds {
            for (n, level) in self.levels.iter().enumerate() {
                let bit = |index: usize, of: usize| index >> (count - 1 - of) & 1 == 1;
                let soft = values.iter().enumerate().map(|(at, (value, weight))| {
                    let mut near = [f32::MAX; 2];
                    for (index, place) in axis.iter().enumerate() {
                        let fits = known.iter().enumerate().all(|(of, k)| {
                            of == n || k.as_ref().is_none_or(|k| k[at] == bit(index, of))
                        });
                        if fits {
                            let far = (value - place) * (value - place);
                            let side = &mut near[usize::from(bit(index, n))];
                            *side = side.min(far);
                        }
                    }
                    (near[1] - near[0]) * weight
                });
                let soft: Vec<f32> = soft.collect();
                read[n] = level.read(&soft);
                if count > 1 {
                    known[n] = Some(level.send(&read[n]));
                }
            }
        }
        let mut bits = read.concat();
        scramble(&mut bits);
        bits
    }
}

fn parities(state: usize) -> u8 {
    let mut out = 0;
    for (n, mask) in PARITIES.iter().enumerate() {
        out |= (((state as u8 & mask).count_ones() & 1) as u8) << n;
    }
    out
}

impl Level {
    /// Encode, leave out and reorder.
    fn send(&self, bits: &[bool]) -> Vec<bool> {
        let mut out = Vec::new();
        let mut state = 0;
        let tail = std::iter::repeat_n(false, TAIL);
        for (bit, mask) in bits.iter().copied().chain(tail).zip(&self.masks) {
            state = (state << 1 | usize::from(bit)) & 0x7F;
            let all = parities(state);
            out.extend(
                (0..4)
                    .filter(|n| mask >> n & 1 == 1)
                    .map(|n| all >> n & 1 == 1),
            );
        }
        match &self.order {
            Some(order) => order.iter().map(|from| out[*from]).collect(),
            None => out,
        }
    }

    /// The likeliest bits. A value above 0 speaks for a 0.
    fn read(&self, soft: &[f32]) -> Vec<bool> {
        let mut values = soft.to_vec();
        if let Some(order) = &self.order {
            for (value, to) in soft.iter().zip(order) {
                values[*to] = *value;
            }
        }
        let mut cost = [f32::MAX / 4.0; STATES];
        cost[0] = 0.0;
        let mut ways: Vec<u64> = Vec::with_capacity(self.masks.len());
        let outputs: [u8; 2 * STATES] = std::array::from_fn(parities);
        let mut rest = &values[..];
        for mask in &self.masks {
            let mut at = [0.0; 4];
            for (n, at) in at.iter_mut().enumerate() {
                if mask >> n & 1 == 1 {
                    *at = rest.first().copied().unwrap_or(0.0);
                    rest = rest.get(1..).unwrap_or(&[]);
                }
            }
            // What each of the 16 outputs costs.
            let price: [f32; 16] = std::array::from_fn(|out| {
                (0..4)
                    .map(|n| if out >> n & 1 == 1 { at[n] } else { 0.0 })
                    .sum()
            });
            let (mut next, mut way) = ([0.0; STATES], 0u64);
            for (state, next) in next.iter_mut().enumerate() {
                // The oldest bit was 0 or 1.
                let low = cost[state >> 1] + price[usize::from(outputs[state])];
                let high =
                    cost[(state >> 1) | (STATES / 2)] + price[usize::from(outputs[state | STATES])];
                if high < low {
                    way |= 1 << state;
                }
                *next = low.min(high);
            }
            let least = next.iter().copied().fold(f32::MAX, f32::min);
            next.iter_mut().for_each(|c| *c -= least);
            cost = next;
            ways.push(way);
        }
        let mut state = 0;
        let mut bits = vec![false; self.masks.len()];
        for (bit, way) in bits.iter_mut().zip(&ways).rev() {
            *bit = state & 1 == 1;
            state = state >> 1 | ((way >> state & 1) as usize) << (TAIL - 1);
        }
        bits.truncate(self.len);
        bits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_reads_what_it_sent_with_cells_that_are_gone() {
        let all = [Points::Four, Points::Sixteen, Points::SixtyFour];
        let codes = all
            .iter()
            .flat_map(|p| [true, false].map(|strong| Code::data(*p, strong, 530)))
            .chain([Code::description()]);
        for code in codes {
            let mut seed = 7u32;
            let mut dice = || {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                seed >> 16 & 1 == 1
            };
            let bits: Vec<bool> = (0..code.bits()).map(|_| dice()).collect();
            let sent = code.encode(&bits);
            assert_eq!(sent.len(), code.cells);
            let power: f32 = sent.iter().map(Complex32::norm_sqr).sum::<f32>() / sent.len() as f32;
            assert!((power - 1.0).abs() < 0.1, "{power}");
            let heard: Vec<(Complex32, f32)> = sent
                .iter()
                .enumerate()
                .map(|(n, c)| (*c, if n % 40 == 3 { 0.0 } else { 1.0 }))
                .collect();
            assert_eq!(code.decode(&heard), bits, "{:?}", code.points);
        }
    }
}
