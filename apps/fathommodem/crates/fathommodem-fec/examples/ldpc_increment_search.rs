// SPDX-License-Identifier: GPL-2.0-or-later

//! Searches for the increment rows of the LDPC codes in
//! `src/ldpc/tables.rs`.
//!
//! Each code can add up to three increments of extra parity, 24 block
//! rows each. Row `j` of an increment checks a few block columns of the
//! first transmission and its own parity block, which takes part in no
//! other check. This program picks those few columns and their shifts.
//! Each row takes the columns with the fewest increment edges so far,
//! some from the information part and some from the parity part, then
//! the shifts that create no 4-cycle at any lifting size and the fewest
//! 6-cycles, from a few hundred random candidates. The search is seeded,
//! so it prints the same tables every run.
//!
//! ```text
//! cargo run --release -p fathommodem-fec --example ldpc_increment_search
//! ```

use fathommodem_fec::{BlockSize, LdpcCode, Rate};

/// Columns of the first transmission.
const NB: usize = 24;
/// Rows per increment.
const ROWS: usize = 24;
/// Increments.
const INCREMENTS: usize = 3;
/// Lifting size shifts are stored for.
const Z_MAX: usize = 96;
/// Random shift candidates tried per row.
const CANDIDATES: usize = 200;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(2_685_821_657_736_338_717)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// The graph at one lifting size: each row lists (column, shift).
struct Lifted {
    z: usize,
    rows: Vec<Vec<(usize, usize)>>,
    /// Rows that touch each column.
    by_col: Vec<Vec<usize>>,
}

impl Lifted {
    fn new(rate: Rate, size: BlockSize) -> Self {
        let code = LdpcCode::new(rate, size);
        let mut rows: Vec<Vec<(usize, usize)>> = Vec::new();
        for (row, col, shift) in code.base_matrix() {
            if rows.len() <= row {
                rows.resize(row + 1, Vec::new());
            }
            rows[row].push((col, shift));
        }
        let mut by_col = vec![Vec::new(); NB];
        for (r, row) in rows.iter().enumerate() {
            for &(c, _) in row {
                by_col[c].push(r);
            }
        }
        Self {
            z: size.lift(),
            rows,
            by_col,
        }
    }

    fn shift(&self, row: usize, col: usize) -> Option<usize> {
        self.rows[row].iter().find(|e| e.0 == col).map(|e| e.1)
    }

    /// 4-cycles and 6-cycles a new row `entries` would close.
    fn cycles(&self, entries: &[(usize, usize)]) -> (usize, usize) {
        let z = self.z;
        let (mut four, mut six) = (0, 0);
        for (i, &(ci, si)) in entries.iter().enumerate() {
            for &(cj, sj) in &entries[i + 1..] {
                // 4-cycles: another row on both columns.
                for &r in &self.by_col[ci] {
                    if let Some(rj) = self.shift(r, cj) {
                        let ri = self.shift(r, ci).unwrap_or(0);
                        if (si + rj + 2 * z - sj - ri).is_multiple_of(z) {
                            four += 1;
                        }
                    }
                }
                // 6-cycles: new row, ci, r2, cm, r3, cj, new row.
                for &r2 in &self.by_col[ci] {
                    let s2i = self.shift(r2, ci).unwrap_or(0);
                    for &(cm, s2m) in &self.rows[r2] {
                        if cm == ci || cm == cj || cm >= NB {
                            continue;
                        }
                        for &r3 in &self.by_col[cm] {
                            if r3 == r2 {
                                continue;
                            }
                            let Some(s3j) = self.shift(r3, cj) else {
                                continue;
                            };
                            let s3m = self.shift(r3, cm).unwrap_or(0);
                            let sum = si + s2m + s3j + 3 * z - s2i - s3m - sj;
                            if sum.is_multiple_of(z) {
                                six += 1;
                            }
                        }
                    }
                }
            }
        }
        (four, six)
    }

    fn push(&mut self, entries: Vec<(usize, usize)>) {
        let r = self.rows.len();
        for &(c, _) in &entries {
            self.by_col[c].push(r);
        }
        self.rows.push(entries);
    }
}

/// Columns each row of each increment checks: (information, parity).
/// Rows that check few columns did best at every rate; higher rates
/// gain from a few more in the first increments. These came from
/// comparing profiles with `examples/increment_gain.rs`.
fn profile(rate: Rate) -> [(usize, usize); INCREMENTS] {
    match rate {
        Rate::R1_2 => [(1, 1), (1, 1), (1, 1)],
        Rate::R2_3 => [(1, 2), (1, 1), (1, 1)],
        Rate::R3_4 => [(2, 1), (2, 1), (1, 1)],
        Rate::R5_6 => [(2, 2), (2, 1), (2, 1)],
    }
}

fn search(rate: Rate, seed: u64) -> Vec<Vec<(usize, usize)>> {
    let mut rng = Rng(seed);
    let mut lifted: Vec<Lifted> = BlockSize::ALL
        .iter()
        .map(|&size| Lifted::new(rate, size))
        .collect();
    let kb = LdpcCode::new(rate, BlockSize::Long).info_bits() / Z_MAX;
    let mut load = [0usize; NB];
    let mut table = Vec::new();
    for (info, parity) in profile(rate) {
        for _ in 0..ROWS {
            let pick = |range: core::ops::Range<usize>, count: usize, rng: &mut Rng| {
                let keys: Vec<u64> = (0..NB).map(|_| rng.next()).collect();
                let mut cols: Vec<usize> = range.collect();
                cols.sort_by_key(|&c| (load[c], keys[c]));
                cols.truncate(count);
                cols
            };
            let mut cols = pick(0..kb, info, &mut rng);
            cols.extend(pick(kb..NB, parity, &mut rng));
            cols.sort_unstable();
            for &c in &cols {
                load[c] += 1;
            }

            let mut best: Option<(usize, Vec<usize>)> = None;
            for _ in 0..CANDIDATES {
                let shifts: Vec<usize> = cols.iter().map(|_| rng.below(Z_MAX)).collect();
                let mut score = 0;
                let mut ok = true;
                for l in &lifted {
                    let entries: Vec<(usize, usize)> = cols
                        .iter()
                        .zip(&shifts)
                        .map(|(&c, &s)| (c, s * l.z / Z_MAX))
                        .collect();
                    let (four, six) = l.cycles(&entries);
                    if four > 0 {
                        ok = false;
                        break;
                    }
                    // Weight the smallest lifting size most.
                    score += six * (Z_MAX / l.z);
                }
                if ok && best.as_ref().is_none_or(|(b, _)| score < *b) {
                    best = Some((score, shifts));
                }
            }
            let (_, shifts) = best.expect("no 4-cycle-free shifts found; try another seed");
            for l in &mut lifted {
                let z = l.z;
                l.push(
                    cols.iter()
                        .zip(&shifts)
                        .map(|(&c, &s)| (c, s * z / Z_MAX))
                        .collect(),
                );
            }
            table.push(cols.into_iter().zip(shifts).collect());
        }
    }
    table
}

fn print_table(name: &str, table: &[Vec<(usize, usize)>]) {
    println!("/// Increment rows, 24 per increment: (block column, shift).");
    println!(
        "pub(super) const {name}: [&[(u8, u8)]; {}] = [",
        table.len()
    );
    for row in table {
        let cells: Vec<String> = row.iter().map(|(c, s)| format!("({c}, {s})")).collect();
        println!("    &[{}],", cells.join(", "));
    }
    println!("];");
    println!();
}

fn main() {
    let specs = [
        ("EXTENSION_1_2", Rate::R1_2),
        ("EXTENSION_2_3", Rate::R2_3),
        ("EXTENSION_3_4", Rate::R3_4),
        ("EXTENSION_5_6", Rate::R5_6),
    ];
    for (index, (name, rate)) in specs.iter().enumerate() {
        let table = search(*rate, 2_000_003 + index as u64 * 7919);
        print_table(name, &table);
    }
}
