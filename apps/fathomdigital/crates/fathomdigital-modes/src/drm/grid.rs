//! Which cell of the signal holds what: pilots, the description of the frame,
//! or data.

use fathomdigital_dsp::Complex32;

/// Samples a second here. Every length below is a whole number of them.
pub(super) const RATE: usize = 12_000;
/// Cells of a frame that describe it.
pub(super) const FAC_CELLS: usize = 45;
/// Seconds of a frame, the same in all modes.
pub(super) const FRAME_S: f64 = 0.4;

/// How robust the signal is. The letters are those of the program that most
/// operators use, so E is what the broadcast standard calls D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Robustness {
    A,
    B,
    E,
}

/// The pilots and lengths of one robustness mode.
pub(super) struct Plan {
    /// Samples of a symbol without its guard, and of the guard.
    pub len: usize,
    pub guard: usize,
    /// Symbols of a frame.
    pub symbols: usize,
    /// First carrier, and the last one of the narrow and the wide signal.
    pub first: i32,
    pub last: [i32; 2],
    /// Carrier and phase, in 1024ths of a turn.
    frequency: [(i32, i32); 3],
    time: &'static [(i32, i32)],
    /// Carriers between scattered pilots over all symbols, and how many
    /// symbols until they repeat.
    pub step: i32,
    pub every: i32,
    k0: i32,
    columns: usize,
    w: &'static [i32],
    z: &'static [i32],
    q: i32,
    strong: [&'static [i32]; 2],
    /// Symbol and carrier.
    fac: [(u8, u8); FAC_CELLS],
}

impl Robustness {
    pub const ALL: [Self; 3] = [Self::A, Self::B, Self::E];

    #[must_use]
    pub fn letter(self) -> char {
        match self {
            Self::A => 'A',
            Self::B => 'B',
            Self::E => 'E',
        }
    }

    pub(super) fn plan(self) -> &'static Plan {
        match self {
            Self::A => &A,
            Self::B => &B,
            Self::E => &E,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Cell {
    Data,
    Fac,
    Pilot(Complex32),
}

/// Every cell of a frame, by symbol and then by carrier from the first one.
pub(super) struct Grid {
    pub plan: &'static Plan,
    pub carriers: usize,
    pub cells: Vec<Cell>,
    /// How many hold data.
    pub data: usize,
}

fn turn(size: f32, phase: i32) -> Complex32 {
    Complex32::from_polar(size, phase as f32 * std::f32::consts::TAU / 1024.0)
}

impl Grid {
    pub fn new(mode: Robustness, wide: bool) -> Self {
        let plan = mode.plan();
        let last = plan.last[usize::from(wide)];
        let root = std::f32::consts::SQRT_2;
        let mut cells = Vec::new();
        for s in 0..plan.symbols as i32 {
            for k in plan.first..=last {
                let mut cell = Cell::Data;
                if plan.fac.contains(&(s as u8, k as u8)) {
                    cell = Cell::Fac;
                }
                let (row, column) = (s % plan.every, s / plan.every);
                let far = k - plan.k0 - plan.step * row;
                if far >= 0 && far % (plan.step * plan.every) == 0 {
                    let p = far / (plan.step * plan.every);
                    let at = row as usize * plan.columns + column as usize;
                    let phase = 4 * plan.z[at] + p * plan.w[at] + p * p * (1 + s) * plan.q;
                    let strong = plan.strong[usize::from(wide)].contains(&k);
                    cell = Cell::Pilot(turn(if strong { 2.0 } else { root }, phase % 1024));
                }
                if s == 0 {
                    if let Some((_, phase)) = plan.time.iter().find(|(at, _)| *at == k) {
                        cell = Cell::Pilot(turn(root, *phase));
                    }
                }
                if let Some(n) = plan.frequency.iter().position(|(at, _)| *at == k) {
                    // Two of them stand between the turns of a symbol here.
                    let half = mode == Robustness::E && n < 2 && s % 2 == 1;
                    let phase = plan.frequency[n].1 + if half { 512 } else { 0 };
                    cell = Cell::Pilot(turn(root, phase));
                }
                cells.push(cell);
            }
        }
        let data = cells.iter().filter(|c| **c == Cell::Data).count();
        Self {
            plan,
            carriers: (last - plan.first + 1) as usize,
            cells,
            data,
        }
    }

    pub fn symbol(&self, s: usize) -> &[Cell] {
        &self.cells[s * self.carriers..(s + 1) * self.carriers]
    }
}

static A: Plan = Plan {
    len: 288,
    guard: 32,
    symbols: 15,
    first: 2,
    last: [54, 58],
    frequency: [(9, 205), (27, 836), (36, 215)],
    time: &[
        (6, 973),
        (7, 205),
        (11, 717),
        (12, 264),
        (15, 357),
        (16, 357),
        (23, 952),
        (29, 440),
        (30, 856),
        (33, 88),
        (34, 88),
        (38, 68),
        (39, 836),
        (41, 836),
        (45, 836),
        (46, 1008),
    ],
    step: 4,
    every: 5,
    k0: 2,
    columns: 3,
    w: &[
        228, 341, 455, 455, 569, 683, 683, 796, 910, 910, 0, 114, 114, 228, 341,
    ],
    z: &[
        0, 81, 248, 18, 106, 106, 122, 116, 31, 129, 129, 39, 33, 32, 111,
    ],
    q: 36,
    strong: [&[2, 4, 50, 54], &[2, 6, 54, 58]],
    #[rustfmt::skip]
    fac: [
        (1, 10), (1, 22), (1, 30), (1, 50), (2, 14), (2, 26), (2, 34), (3, 18), (3, 30),
        (3, 38), (4, 22), (4, 34), (4, 42), (5, 18), (5, 26), (5, 38), (5, 46), (6, 22),
        (6, 30), (6, 42), (6, 50), (7, 26), (7, 34), (7, 46), (8, 10), (8, 30), (8, 38),
        (8, 50), (9, 14), (9, 34), (9, 42), (10, 18), (10, 38), (10, 46), (11, 10), (11, 22),
        (11, 42), (11, 50), (12, 14), (12, 26), (12, 46), (13, 18), (13, 30), (14, 22), (14, 34),
    ],
};

static B: Plan = Plan {
    len: 256,
    guard: 64,
    symbols: 15,
    first: 1,
    last: [45, 51],
    frequency: [(8, 331), (24, 651), (32, 555)],
    time: &[
        (6, 304),
        (10, 331),
        (11, 108),
        (14, 620),
        (17, 192),
        (18, 704),
        (27, 44),
        (28, 432),
        (30, 588),
        (33, 844),
        (34, 651),
        (38, 651),
        (40, 651),
        (41, 460),
        (44, 944),
    ],
    step: 2,
    every: 3,
    k0: 1,
    columns: 5,
    w: &[512, 0, 512, 0, 512, 0, 512, 0, 512, 0, 512, 0, 512, 0, 512],
    z: &[
        0, 57, 164, 64, 12, 168, 255, 161, 106, 118, 25, 232, 132, 233, 38,
    ],
    q: 12,
    strong: [&[1, 3, 43, 45], &[1, 3, 49, 51]],
    #[rustfmt::skip]
    fac: [
        (0, 21), (1, 11), (1, 23), (1, 35), (2, 13), (2, 25), (2, 37), (3, 15), (3, 27),
        (3, 39), (4, 5), (4, 17), (4, 29), (4, 41), (5, 7), (5, 19), (5, 31), (6, 9),
        (6, 21), (6, 33), (7, 11), (7, 23), (7, 35), (8, 13), (8, 25), (8, 37), (9, 15),
        (9, 27), (9, 39), (10, 5), (10, 17), (10, 29), (10, 41), (11, 7), (11, 19), (11, 31),
        (12, 9), (12, 21), (12, 33), (13, 11), (13, 23), (13, 35), (14, 13), (14, 25), (14, 37),
    ],
};

static E: Plan = Plan {
    len: 160,
    guard: 80,
    symbols: 20,
    first: 1,
    last: [29, 31],
    frequency: [(5, 788), (15, 1014), (20, 332)],
    time: &[
        (7, 432),
        (8, 331),
        (13, 108),
        (14, 620),
        (21, 192),
        (22, 704),
        (26, 44),
        (27, 304),
    ],
    step: 1,
    every: 4,
    k0: 1,
    columns: 5,
    w: &[
        512, 0, 512, 0, 512, 0, 512, 0, 512, 0, 512, 0, 512, 0, 512, 0, 512, 0, 512, 0,
    ],
    z: &[
        0, 57, 164, 64, 12, 168, 255, 161, 106, 118, 25, 232, 132, 233, 38, 168, 255, 161, 106, 118,
    ],
    q: 10,
    strong: [&[1, 29], &[1, 31]],
    #[rustfmt::skip]
    fac: [
        (1, 7), (1, 23), (2, 8), (2, 16), (2, 24), (3, 9), (3, 17), (4, 10), (4, 18),
        (5, 11), (5, 19), (6, 4), (6, 12), (7, 13), (7, 21), (8, 6), (8, 14), (8, 22),
        (9, 7), (9, 23), (10, 8), (10, 16), (10, 24), (11, 9), (11, 13), (11, 17), (12, 10),
        (12, 18), (13, 11), (13, 19), (14, 4), (14, 12), (14, 16), (15, 13), (15, 21), (16, 6),
        (16, 14), (16, 22), (17, 7), (17, 23), (18, 8), (18, 16), (18, 24), (19, 9), (19, 17),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_lasts_the_same_and_describes_itself() {
        for mode in Robustness::ALL {
            let plan = mode.plan();
            let samples = plan.symbols * (plan.len + plan.guard);
            assert_eq!(samples, (FRAME_S * RATE as f64) as usize);
            for wide in [false, true] {
                let grid = Grid::new(mode, wide);
                let fac = grid.cells.iter().filter(|c| **c == Cell::Fac).count();
                assert_eq!(fac, FAC_CELLS, "{mode:?} {wide}");
            }
        }
    }
}
