// SPDX-License-Identifier: GPL-2.0-or-later

//! Error rates and CPU cost of the LDPC codes on an ideal BPSK channel.
//!
//! Each code sends random words as BPSK through white Gaussian noise
//! and decodes the exact channel LLRs, so the curves show the code alone,
//! without a modem. The cost table times encoding and decoding on one
//! core.
//!
//! ```text
//! cargo run --release -p fathommodem-fec --example fec_cost [words]
//! ```

use std::time::Instant;

use fathommodem_fec::{BlockSize, Decoder, LdpcCode, Rate, MAX_INCREMENTS};

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    fn gaussian(&mut self) -> f64 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
}

fn bit(bytes: &[u8], i: usize) -> u8 {
    (bytes[i / 8] >> (7 - i % 8)) & 1
}

struct Point {
    bit_errors: usize,
    word_errors: usize,
    iterations: u64,
    decode_s: f64,
}

fn run_point(code: &LdpcCode, eb_n0_db: f64, words: usize, noise: &mut Noise) -> Point {
    // Information bits per channel bit, counting every increment.
    let overall = code.info_bits() as f64 / code.codeword_bits() as f64;
    let es_n0 = 10f64.powf(eb_n0_db / 10.0) * overall;
    let sigma = (1.0 / (2.0 * es_n0)).sqrt();
    let mut decoder = Decoder::new(code);
    let mut info = vec![0u8; code.info_bytes()];
    let mut word = vec![0u8; code.codeword_bytes()];
    let mut out = vec![0u8; code.info_bytes()];
    let mut llrs = vec![0f32; code.codeword_bits()];
    let mut point = Point {
        bit_errors: 0,
        word_errors: 0,
        iterations: 0,
        decode_s: 0.0,
    };
    for _ in 0..words {
        for byte in &mut info {
            *byte = noise.next() as u8;
        }
        code.encode(&info, &mut word).expect("encode");
        for (i, llr) in llrs.iter_mut().enumerate() {
            let x = if bit(&word, i) == 0 { 1.0 } else { -1.0 };
            let y = x + sigma * noise.gaussian();
            *llr = (2.0 * y / (sigma * sigma)) as f32;
        }
        let t = Instant::now();
        let result = decoder.decode(&llrs, &mut out).expect("decode");
        point.decode_s += t.elapsed().as_secs_f64();
        point.iterations += u64::from(result.iterations);
        let errors: u32 = info
            .iter()
            .zip(&out)
            .map(|(a, b)| (a ^ b).count_ones())
            .sum();
        point.bit_errors += errors as usize;
        point.word_errors += usize::from(errors > 0);
    }
    point
}

fn main() {
    let words: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(400);
    let mut noise = Noise(0x2545_f491_4f6c_dd1d);

    println!("BPSK on AWGN, {words} words per point, at most 20 iterations");
    println!(
        "{:<5} {:>5} {:>8} {:>10} {:>8} {:>8}",
        "rate", "n", "Eb/N0 dB", "BER", "FER", "iter"
    );
    let grid: [(Rate, &[f64]); 4] = [
        (Rate::R1_2, &[1.0, 1.5, 2.0, 2.5]),
        (Rate::R2_3, &[2.0, 2.5, 3.0, 3.5]),
        (Rate::R3_4, &[2.5, 3.0, 3.5, 4.0]),
        (Rate::R5_6, &[3.5, 4.0, 4.5, 5.0]),
    ];
    for size in [BlockSize::Short, BlockSize::Long] {
        for (rate, points) in grid {
            let code = LdpcCode::new(rate, size);
            let (num, den) = rate.fraction();
            for &eb_n0 in points {
                let p = run_point(&code, eb_n0, words, &mut noise);
                println!(
                    "{:<5} {:>5} {:>8.1} {:>10.2e} {:>8.4} {:>8.2}",
                    format!("{num}/{den}"),
                    code.codeword_bits(),
                    eb_n0,
                    p.bit_errors as f64 / (words * code.info_bits()) as f64,
                    p.word_errors as f64 / words as f64,
                    p.iterations as f64 / words as f64,
                );
            }
        }
    }

    println!();
    println!("CPU cost on one core");
    println!(
        "{:<5} {:>5} {:>12} {:>14} {:>14} {:>14}",
        "rate", "n", "encode Mb/s", "us/iter/word", "decode Mb/s", "at Eb/N0 dB"
    );
    for size in BlockSize::ALL {
        for rate in Rate::ALL {
            let code = LdpcCode::new(rate, size);
            let (num, den) = rate.fraction();
            let info = vec![0x5au8; code.info_bytes()];
            let mut word = vec![0u8; code.codeword_bytes()];
            let reps = 2000;
            let t = Instant::now();
            for _ in 0..reps {
                code.encode(std::hint::black_box(&info), &mut word)
                    .expect("encode");
            }
            let encode_mbps = (reps * code.info_bits()) as f64 / t.elapsed().as_secs_f64() / 1e6;
            // Decode at the third point of the curve above: a busy decoder.
            let eb_n0 = grid
                .iter()
                .find(|(r, _)| *r == rate)
                .map_or(3.0, |(_, p)| p[1]);
            let p = run_point(&code, eb_n0, words.max(200), &mut noise);
            let n_words = words.max(200);
            let per_iter = p.decode_s / p.iterations.max(1) as f64 * 1e6;
            let decode_mbps = (n_words * code.info_bits()) as f64 / p.decode_s / 1e6;
            println!(
                "{:<5} {:>5} {:>12.1} {:>14.2} {:>14.2} {:>14.1}",
                format!("{num}/{den}"),
                code.codeword_bits(),
                encode_mbps,
                per_iter,
                decode_mbps,
                eb_n0
            );
        }
    }

    println!();
    println!("Decoding with every increment of extra parity, n = 2304, one core");
    println!(
        "{:<5} {:>5} {:>14} {:>14} {:>8} {:>14}",
        "rate", "incr", "us/iter/word", "us/word", "iter", "at Eb/N0 dB"
    );
    // Near where a tenth of the words fail, from `increment_gain`.
    let thresholds: [(Rate, [f64; 4]); 4] = [
        (Rate::R1_2, [1.6, 0.8, 0.5, 0.4]),
        (Rate::R2_3, [2.1, 1.0, 0.6, 0.4]),
        (Rate::R3_4, [2.6, 1.1, 0.6, 0.3]),
        (Rate::R5_6, [3.3, 1.2, 0.6, 0.3]),
    ];
    for (rate, points) in thresholds {
        let (num, den) = rate.fraction();
        for (increments, &eb_n0) in points.iter().enumerate().take(MAX_INCREMENTS + 1) {
            let code = LdpcCode::with_increments(rate, BlockSize::Long, increments).expect("code");
            let n_words = words.max(200);
            let p = run_point(&code, eb_n0, n_words, &mut noise);
            println!(
                "{:<5} {:>5} {:>14.2} {:>14.1} {:>8.2} {:>14.1}",
                format!("{num}/{den}"),
                increments,
                p.decode_s / p.iterations.max(1) as f64 * 1e6,
                p.decode_s / n_words as f64 * 1e6,
                p.iterations as f64 / n_words as f64,
                eb_n0
            );
        }
    }
}
