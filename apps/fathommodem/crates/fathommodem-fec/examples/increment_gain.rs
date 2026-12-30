// SPDX-License-Identifier: GPL-2.0-or-later

//! What extra parity buys over sending the same codeword again.
//!
//! For each code, and for one to four transmissions, this finds the
//! signal-to-noise ratio per channel bit at which a codeword fails to
//! decode one time in ten, two ways:
//!
//! - repeat: every transmission is the first one again, and the
//!   receiver adds up the soft values (soft combining);
//! - increments: each transmission after the first is the next
//!   increment of extra parity, and the receiver decodes the longer,
//!   lower-rate code.
//!
//! The channel is BPSK in white Gaussian noise, or with `fading F`, in
//! white Gaussian noise with `F` Rayleigh gains drawn afresh for each
//! transmission, the codeword's bits taking them in turn. `F = 1` holds
//! one gain across the whole transmission: a slow fade, with a retry
//! seconds later on a different one. A larger `F` stands for a fade that
//! changes within the frame and an interleaver that spreads each
//! codeword across it, as on a typical HF path. Both ways send the same number of bits, so
//! the difference between the two columns is the gain from extra parity.
//!
//! ```text
//! cargo run --release -p fathommodem-fec --example increment_gain [words] [fading F]
//! ```

use fathommodem_fec::{BlockSize, Decoder, LdpcCode, Rate, MAX_INCREMENTS};

/// Failure rate the thresholds are measured at.
const TARGET_FER: f64 = 0.1;
/// Step of the signal-to-noise search, dB.
const STEP_DB: f64 = 0.25;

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
    /// Amplitude with unit mean power and a Rayleigh distribution.
    fn rayleigh(&mut self) -> f64 {
        (-self.uniform().ln()).sqrt()
    }
}

fn bit(bytes: &[u8], i: usize) -> u8 {
    (bytes[i / 8] >> (7 - i % 8)) & 1
}

#[derive(Clone, Copy, PartialEq)]
enum Method {
    Repeat,
    Increments,
}

struct Trial {
    /// Independent Rayleigh gains per transmission; 0 for none.
    fades: usize,
    words: usize,
}

impl Trial {
    /// Failure rate with `sends` transmissions at `es_n0_db` per bit.
    fn fer(&self, rate: Rate, size: BlockSize, method: Method, sends: usize, es_n0_db: f64) -> f64 {
        let increments = if method == Method::Increments {
            sends - 1
        } else {
            0
        };
        let code = LdpcCode::with_increments(rate, size, increments).expect("code");
        let n = code.increment_bits();
        let mut decoder = Decoder::new(&code);
        let sigma = (1.0 / (2.0 * 10f64.powf(es_n0_db / 10.0))).sqrt();
        let mut noise = Noise(0x2545_f491_4f6c_dd1d ^ (es_n0_db.to_bits() >> 3));
        let mut info = vec![0u8; code.info_bytes()];
        let mut word = vec![0u8; code.codeword_bytes()];
        let mut out = vec![0u8; code.info_bytes()];
        let mut llrs = vec![0f32; code.codeword_bits()];
        let mut failures = 0;
        for _ in 0..self.words {
            for byte in &mut info {
                *byte = noise.next() as u8;
            }
            code.encode(&info, &mut word).expect("encode");
            llrs.fill(0.0);
            for send in 0..sends {
                let gains: Vec<f64> = (0..self.fades.max(1))
                    .map(|_| {
                        if self.fades > 0 {
                            noise.rayleigh()
                        } else {
                            1.0
                        }
                    })
                    .collect();
                let base = if method == Method::Increments {
                    send * n
                } else {
                    0
                };
                for (i, llr) in llrs.iter_mut().enumerate().skip(base).take(n) {
                    // The interleaver spreads each codeword over the
                    // frame, so neighbouring bits see different fades.
                    let gain = gains[i % gains.len()];
                    let x = if bit(&word, i) == 0 { gain } else { -gain };
                    let y = x + sigma * noise.gaussian();
                    *llr += (2.0 * gain * y / (sigma * sigma)) as f32;
                }
            }
            let result = decoder.decode(&llrs, &mut out).expect("decode");
            if !result.converged || out != info {
                failures += 1;
            }
        }
        failures as f64 / self.words as f64
    }

    /// Lowest signal-to-noise ratio per channel bit, in dB, with a
    /// failure rate at or below [`TARGET_FER`], interpolated between
    /// grid points.
    fn threshold(&self, rate: Rate, size: BlockSize, method: Method, sends: usize) -> f64 {
        // Start below the capacity of a Gaussian channel at the overall rate.
        let overall = rate.value() / sends as f64;
        let start = 10.0 * ((2f64.powf(2.0 * overall) - 1.0) / 2.0).log10() - 1.0;
        let mut start = (start / STEP_DB).floor() * STEP_DB;
        if self.fades > 0 {
            start += 1.0;
        }
        let mut previous: (f64, f64) = (start - STEP_DB, 1.0);
        for step in 0..120 {
            let snr = start + step as f64 * STEP_DB;
            let fer = self.fer(rate, size, method, sends, snr);
            if fer <= TARGET_FER {
                let (p_snr, p_fer) = previous;
                let (a, b) = (p_fer.max(1e-3).log10(), fer.max(1e-3).log10());
                let t = TARGET_FER.log10();
                return if a > b {
                    p_snr + (snr - p_snr) * (a - t) / (a - b)
                } else {
                    snr
                };
            }
            previous = (snr, fer);
        }
        f64::NAN
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let words: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(400);
    let fades: usize = match args.next().as_deref() {
        Some("fading") => args.next().and_then(|a| a.parse().ok()).unwrap_or(1),
        _ => 0,
    };
    let trial = Trial { fades, words };
    let channel = match fades {
        0 => "white Gaussian noise".to_string(),
        1 => "one Rayleigh gain per transmission".to_string(),
        f => format!("{f} Rayleigh gains per transmission, interleaved"),
    };
    println!("BPSK, {channel}, {words} words per point, at most 20 iterations");
    println!("Es/N0 per channel bit, dB, where 1 codeword in 10 fails");
    println!(
        "{:<5} {:>5} {:>5} {:>8} {:>8} {:>8} {:>8}",
        "rate", "n", "sends", "rate'", "repeat", "extra", "gain"
    );
    // One thread per code; print in order.
    let codes: Vec<(BlockSize, Rate)> = [BlockSize::Short, BlockSize::Long]
        .into_iter()
        .flat_map(|size| Rate::ALL.into_iter().map(move |rate| (size, rate)))
        .collect();
    let tables: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = codes
            .iter()
            .map(|&(size, rate)| {
                let trial = &trial;
                scope.spawn(move || table(trial, size, rate))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("worker"))
            .collect()
    });
    for lines in tables {
        print!("{lines}");
    }
}

fn table(trial: &Trial, size: BlockSize, rate: Rate) -> String {
    let (num, den) = rate.fraction();
    let mut lines = String::new();
    for sends in 1..=1 + MAX_INCREMENTS {
        let repeat = trial.threshold(rate, size, Method::Repeat, sends);
        let extra = trial.threshold(rate, size, Method::Increments, sends);
        lines += &format!(
            "{:<5} {:>5} {:>5} {:>8} {:>8.2} {:>8.2} {:>8.2}\n",
            format!("{num}/{den}"),
            size.codeword_bits(),
            sends,
            format!("{num}/{}", den as usize * sends),
            repeat,
            extra,
            repeat - extra
        );
    }
    lines
}
