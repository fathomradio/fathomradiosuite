// SPDX-License-Identifier: GPL-2.0-or-later

//! CPU cost of the broadcast pieces on one core.
//!
//! Times the GF(256) row operation, fountain encoding and decoding at a
//! few block sizes and loss patterns, zstd compression, and ed25519
//! signing and checking.
//!
//! ```text
//! cargo run --release -p fathommodem-broadcast --example broadcast_cost
//! ```

use std::hint::black_box;
use std::time::Instant;

use fathommodem_broadcast::fountain::{BlockDecoder, BlockEncoder};
use fathommodem_broadcast::{build, gf256, meta, BuildOptions, SigningKey};

fn bytes(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

/// Text that compresses about as well as a typical bulletin.
fn text(len: usize) -> Vec<u8> {
    let words = [
        "net",
        "control",
        "station",
        "N0CALL",
        "check",
        "in",
        "traffic",
        "bulletin",
        "grid",
        "FN31",
        "frequency",
        "band",
        "conditions",
        "report",
        "signal",
        "noise",
        "the",
        "and",
        "for",
        "with",
        "update",
        "schedule",
        "emergency",
        "drill",
        "power",
        "antenna",
    ];
    let mut state = 99u64;
    let mut out = Vec::with_capacity(len + 16);
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(words[(state % words.len() as u64) as usize].as_bytes());
        out.push(if state.is_multiple_of(11) {
            b'\n'
        } else {
            b' '
        });
    }
    out.truncate(len);
    out
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// Decode one block of `k` symbols of `t` bytes from the given symbol
/// indices; return (milliseconds, symbols used).
fn decode_block(k: usize, t: usize, esis: impl Iterator<Item = u32>) -> (f64, usize) {
    let data = bytes(k * t, k as u64);
    let mut encoder = BlockEncoder::new(1, 0, &data, k, t);
    let symbols: Vec<(u32, Vec<u8>)> = esis
        .take(k + 8)
        .map(|esi| {
            let mut s = vec![0; t];
            encoder.encode(esi, &mut s);
            (esi, s)
        })
        .collect();
    let start = Instant::now();
    let mut decoder = BlockDecoder::new(1, 0, k, t);
    let mut used = 0;
    for (esi, s) in &symbols {
        decoder.push(*esi, s);
        used += 1;
        if decoder.is_complete() {
            break;
        }
    }
    let out = decoder.solve().expect("enough symbols");
    let elapsed = ms(start);
    assert_eq!(out, data);
    (elapsed, used)
}

fn main() {
    let t = 260;
    println!("GF(256) row operation (dst += c * src), {t}-byte symbols");
    let src = bytes(t, 1);
    let mut dst = bytes(t, 2);
    let reps = 200_000;
    let start = Instant::now();
    for i in 0..reps {
        gf256::mul_add(black_box(&mut dst), black_box(&src), (i % 254 + 2) as u8);
    }
    let elapsed = start.elapsed().as_secs_f64();
    println!(
        "  {:.0} MB/s, {:.0} ns per symbol",
        (reps * t) as f64 / elapsed / 1e6,
        elapsed / reps as f64 * 1e9
    );

    println!();
    println!("fountain encode, one repair symbol of {t} bytes");
    for k in [64, 256, 1024] {
        let data = bytes(k * t, 3);
        let mut encoder = BlockEncoder::new(1, 0, &data, k, t);
        let mut out = vec![0; t];
        let count = 200;
        let start = Instant::now();
        for esi in 0..count {
            encoder.encode(k as u32 + esi, &mut out);
        }
        println!(
            "  k = {k:>4}: {:>7.3} ms per symbol",
            ms(start) / f64::from(count)
        );
    }

    println!();
    println!("fountain decode, one block of {t}-byte symbols");
    println!(
        "  {:>5} {:<34} {:>9} {:>11} {:>6}",
        "k", "symbols received", "total ms", "per sym us", "extra"
    );
    for k in [64, 256, 1024] {
        let cases: [(&str, Box<dyn Iterator<Item = u32>>); 3] = [
            ("all source symbols", Box::new(0..)),
            (
                "1 in 5 source lost, then repair",
                Box::new((0..k as u32).filter(|e| e % 5 != 2).chain(k as u32..)),
            ),
            ("repair only (worst case)", Box::new(k as u32..)),
        ];
        for (name, esis) in cases {
            let (total, used) = decode_block(k, t, esis);
            println!(
                "  {k:>5} {name:<34} {total:>9.2} {:>11.1} {:>6}",
                total * 1000.0 / used as f64,
                used - k
            );
        }
    }

    println!();
    println!("file preparation: zstd, SHA-256 file ID and ed25519");
    let key = SigningKey::from_seed(&[5; 32]);
    for (name, file) in [("text", text(150_000)), ("random", bytes(150_000, 4))] {
        let options = BuildOptions {
            compress: true,
            signing_key: Some(&key),
            type_hint: "",
        };
        let start = Instant::now();
        let prepared = build(&file, "f", "N0CALL", options).expect("build");
        let build_ms = ms(start);
        let start = Instant::now();
        let got =
            meta::finish(prepared.file_id, &prepared.record, &prepared.content).expect("finish");
        let parse_ms = ms(start);
        assert_eq!(got.contents, file);
        println!(
            "  {name:<6} {} -> {} bytes; compress + hash + sign {build_ms:.2} ms, hash + check + decompress {parse_ms:.2} ms",
            file.len(),
            prepared.content.len(),
        );
    }
}
