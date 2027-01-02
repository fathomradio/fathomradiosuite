// SPDX-License-Identifier: GPL-2.0-or-later

//! Searches for the LDPC base matrices in `src/ldpc/tables.rs`.
//!
//! The parity part of every base matrix is fixed: a dual-diagonal
//! staircase with a weight-3 first column (see `src/ldpc/mod.rs`). This
//! program places the information columns. Each column takes the rows
//! with the fewest edges so far, then the shifts that create no 4-cycle
//! at any lifting size and the fewest 6-cycles, from a few hundred
//! random candidates. The search is seeded, so it prints the same tables
//! every run.
//!
//! ```text
//! cargo run --release -p fathommodem-fec --example ldpc_search
//! ```

/// Base matrix columns.
const NB: usize = 24;
/// Largest lifting size. Shifts are stored for it and scaled down.
const Z_MAX: usize = 96;
/// Lifting sizes the codes are used at.
const LIFTS: [usize; 3] = [32, 64, 96];
/// Random shift candidates tried per column.
const CANDIDATES: usize = 400;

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

/// One edge of the base graph: row, column, shift at `Z_MAX`.
#[derive(Clone, Copy)]
struct Edge {
    row: usize,
    col: usize,
    shift: usize,
}

fn scaled(shift: usize, z: usize, structural: bool) -> usize {
    if structural {
        shift % z
    } else {
        shift * z / Z_MAX
    }
}

struct Graph {
    mb: usize,
    /// `edges[col]` lists (row, shift, structural) for that column.
    cols: Vec<Vec<(usize, usize, bool)>>,
}

impl Graph {
    fn new(mb: usize) -> Self {
        let kb = NB - mb;
        let mut cols = vec![Vec::new(); NB];
        // First parity column: rows 0, mb/2, mb-1 with shifts 1, 0, 1.
        cols[kb] = vec![(0, 1, true), (mb / 2, 0, true), (mb - 1, 1, true)];
        // Staircase: parity column j (1..mb) has rows j-1 and j, shift 0.
        for j in 1..mb {
            cols[kb + j] = vec![(j - 1, 0, true), (j, 0, true)];
        }
        Self { mb, cols }
    }

    fn shift(&self, col: usize, row: usize, z: usize) -> Option<usize> {
        self.cols[col]
            .iter()
            .find(|e| e.0 == row)
            .map(|&(_, s, st)| scaled(s, z, st))
    }

    fn row_load(&self) -> Vec<usize> {
        let mut load = vec![0; self.mb];
        for col in &self.cols {
            for e in col {
                load[e.0] += 1;
            }
        }
        load
    }

    /// 4-cycles through column `c` at lifting size `z`.
    fn four_cycles(&self, c: usize, z: usize) -> usize {
        let mut count = 0;
        let mine = &self.cols[c];
        for other in 0..NB {
            if other == c {
                continue;
            }
            for (i, &(ra, ..)) in mine.iter().enumerate() {
                for &(rb, ..) in &mine[i + 1..] {
                    let (Some(oa), Some(ob)) = (self.shift(other, ra, z), self.shift(other, rb, z))
                    else {
                        continue;
                    };
                    let ma = self.shift(c, ra, z).unwrap_or(0);
                    let mb = self.shift(c, rb, z).unwrap_or(0);
                    if (ma + ob + z * 2 - mb - oa).is_multiple_of(z) {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// 6-cycles through column `c` at lifting size `z`.
    fn six_cycles(&self, c: usize, z: usize) -> usize {
        let mut count = 0;
        let mine = &self.cols[c];
        for &(r1, ..) in mine {
            for &(r2, ..) in mine {
                if r1 == r2 {
                    continue;
                }
                let s10 = self.shift(c, r1, z).unwrap_or(0);
                let s20 = self.shift(c, r2, z).unwrap_or(0);
                for c1 in 0..NB {
                    if c1 == c {
                        continue;
                    }
                    let Some(s11) = self.shift(c1, r1, z) else {
                        continue;
                    };
                    for r3 in 0..self.mb {
                        if r3 == r1 || r3 == r2 {
                            continue;
                        }
                        let Some(s31) = self.shift(c1, r3, z) else {
                            continue;
                        };
                        for c2 in 0..NB {
                            if c2 == c || c2 == c1 {
                                continue;
                            }
                            let (Some(s32), Some(s22)) =
                                (self.shift(c2, r3, z), self.shift(c2, r2, z))
                            else {
                                continue;
                            };
                            let sum = s10 + s31 + s22 + 3 * z - s11 - s32 - s20;
                            if sum.is_multiple_of(z) {
                                count += 1;
                            }
                        }
                    }
                }
            }
        }
        count
    }
}

fn search(mb: usize, weights: &[usize], seed: u64) -> Vec<Edge> {
    let kb = NB - mb;
    assert_eq!(weights.len(), kb);
    let mut rng = Rng(seed);
    let mut graph = Graph::new(mb);
    for (col, &weight) in weights.iter().enumerate() {
        // Rows with the fewest edges, ties broken at random.
        let load = graph.row_load();
        let mut rows: Vec<usize> = (0..mb).collect();
        let keys: Vec<u64> = (0..mb).map(|_| rng.next()).collect();
        rows.sort_by_key(|&r| (load[r], keys[r]));
        rows.truncate(weight);
        rows.sort_unstable();

        let mut best: Option<(usize, Vec<usize>)> = None;
        for _ in 0..CANDIDATES {
            let shifts: Vec<usize> = rows.iter().map(|_| rng.below(Z_MAX)).collect();
            graph.cols[col] = rows
                .iter()
                .zip(&shifts)
                .map(|(&r, &s)| (r, s, false))
                .collect();
            if LIFTS.iter().any(|&z| graph.four_cycles(col, z) > 0) {
                continue;
            }
            // Weight the smallest lifting size most: it has the most cycles.
            let score: usize = LIFTS
                .iter()
                .map(|&z| graph.six_cycles(col, z) * (Z_MAX / z))
                .sum();
            if best.as_ref().is_none_or(|(b, _)| score < *b) {
                best = Some((score, shifts));
            }
        }
        let (_, shifts) = best.expect("no 4-cycle-free shifts found; try another seed");
        graph.cols[col] = rows
            .iter()
            .zip(&shifts)
            .map(|(&r, &s)| (r, s, false))
            .collect();
    }
    let mut edges = Vec::new();
    for (col, entries) in graph.cols.iter().enumerate().take(kb) {
        for &(row, shift, _) in entries {
            edges.push(Edge { row, col, shift });
        }
    }
    edges
}

fn print_table(name: &str, mb: usize, edges: &[Edge]) {
    let kb = NB - mb;
    println!("/// Information part, {mb} rows by {kb} columns. `-1` is an empty block.");
    println!("pub(super) const {name}: [[i8; {kb}]; {mb}] = [");
    for row in 0..mb {
        let cells: Vec<String> = (0..kb)
            .map(|col| {
                edges
                    .iter()
                    .find(|e| e.row == row && e.col == col)
                    .map_or("-1".to_string(), |e| e.shift.to_string())
            })
            .collect();
        println!("    [{}],", cells.join(", "));
    }
    println!("];");
    println!();
}

fn main() {
    let mut w12 = vec![6, 6, 6];
    w12.resize(12, 3);
    let mut w23 = vec![6, 6];
    w23.resize(16, 3);
    let mut w34 = vec![5, 5];
    w34.resize(18, 3);
    let mut w56 = vec![4, 4];
    w56.resize(20, 3);
    let specs: [(&str, usize, Vec<usize>); 4] = [
        ("RATE_1_2", 12, w12),
        ("RATE_2_3", 8, w23),
        ("RATE_3_4", 6, w34),
        ("RATE_5_6", 4, w56),
    ];
    for (index, (name, mb, weights)) in specs.iter().enumerate() {
        let edges = search(*mb, weights, 1_000_003 + index as u64 * 7919);
        print_table(name, *mb, &edges);
    }
}
