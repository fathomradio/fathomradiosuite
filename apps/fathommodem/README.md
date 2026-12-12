# Thalweg

Thalweg is an open-source HF data modem and a one-to-many broadcast file transfer program, written in Rust.

It sends keyboard and message traffic on HF. A two-port TCP command and data interface works with existing HF mail clients. In broadcast mode, many receivers can collect one file from any packets they hear, without asking the sender for a missing block.

## Goals

- An adaptive OFDM physical layer in three occupied bandwidths (about 500 Hz, 2300 Hz, and 2800 Hz) and a robust low-SNR profile. Pilots and channel estimation for fading, LDPC forward error correction, interleaving, PAPR control, and tolerance of frequency offset and drift.
- A link layer with ARQ and incremental redundancy (HARQ), rate adaptation, a session handshake, and station identification sent in plain text.
- Broadcast file transfer with an in-house GF(256) fountain code. Payloads can be compressed with zstd. An optional ed25519 signature checks authenticity. Signing is not encryption.
- Interfaces: the TCP host interface, KISS, a native API, a command-line tool, and later a web UI with a waterfall, compiled to WASM. CAT and PTT go through Hamlib and rigctld.
- The modem should run well on a Raspberry Pi 5. Core crates stay `no_std`-friendly where that is practical.
- A channel simulator (AWGN, the Watterson model at good, moderate, and poor severity, frequency drift, and QRM) and a bit-error-rate and throughput harness. Simulator tests never key a radio.

## Status

Early development. The workspace, license checks, and crate boundaries are in place. The modem's OFDM physical layer, the fountain code, and the host interface are not implemented yet. `thalweg-dsp` has filtering, resampling, and FFT helpers. `thalweg-fec` has LDPC codes at rates 1/2, 2/3, 3/4, and 5/6 in 768-, 1536-, and 2304-bit codewords, and an interleaver across codewords; the decode stage in `thalweg-rt` spreads codewords over a pool of decoder threads. The simulator has AWGN, two-path fading, frequency offset and drift, QRM, and a bit-error-rate and throughput harness, run with `thalweg sim`; `--fec` adds the LDPC code and `--interleave` the interleaver to the reference modem. The harness runs the receiver through the threaded pipeline in `thalweg-rt`; `--cpu` prints CPU time per thread, `--pace` feeds audio in real time to check for capture overruns, and `--single-thread` runs everything on one thread. The broadcast crate has a packet header and a serialization round trip.

## Crate layout

Crates live under `crates/`.

| Crate | Role |
| --- | --- |
| `thalweg-dsp` | Filtering, resampling, and other baseband helpers. |
| `thalweg-fec` | Forward error correction and interleaving. |
| `thalweg-phy` | OFDM physical layer. |
| `thalweg-link` | Sessions, ARQ, incremental redundancy, and station identification. |
| `thalweg-broadcast` | Fountain-code broadcast file transfer. |
| `thalweg-hostif` | TCP host interface, KISS, and the native API. |
| `thalweg-sim` | Channel simulator and measurement harness. |
| `thalweg-rt` | Threaded receive and transmit pipeline, with a single-thread mode, overrun accounting, and per-thread CPU reports. |
| `thalweg` | Command-line tool. `sim` runs the simulator; `tx-file`, `rx`, and `serve` are stubs. |

## Building

Install a stable Rust toolchain. `rust-toolchain.toml` selects stable, including rustfmt and clippy. No system libraries are required to build this tree. Radio control will use Hamlib (`rigctld`) later.

```bash
cargo build --workspace
cargo test --workspace
```

The workspace includes a binary, so `Cargo.lock` is part of the tree.

## Testing

Continuous integration is not running. Before a pull request, run the checks in [CONTRIBUTING.md](CONTRIBUTING.md) and paste the results:

```bash
cargo fmt --check
cargo clippy --workspace -- -D warnings
cargo test --workspace
cargo deny check
scripts/check-example-calls.sh
```

`cargo deny check` needs cargo-deny (`cargo install cargo-deny --locked`). Example callsigns and the example grid live in [`scripts/example-calls.txt`](scripts/example-calls.txt).

## Simulator

`thalweg sim` sends random bits through a channel at a list of SNR points and prints the bit-error rate, frame-error rate, and throughput. Until the modem exists it uses a reference 100-baud two-tone FSK modem whose error rates have closed forms, which checks the channel and the SNR bookkeeping. The SNR is measured in 3000 Hz unless `--noise-bandwidth-hz` says otherwise.

```bash
# Poor two-path fading (2 ms, 1 Hz), 20 Hz off frequency, a heterodyne 10 dB down
cargo run --release -- sim --channel poor --snr-db 0,5,10,15 --offset-hz 20 --qrm 2200:-10

# Moderate fading at the default SNR points, comma-separated output
cargo run --release -- sim --channel moderate --csv
```

`--channel` takes `awgn`, `good` (0.5 ms, 0.1 Hz), `moderate` (1 ms, 0.5 Hz), or `poor` (2 ms, 1 Hz). `--delay-ms` and `--spread-hz` override the fading profile. `--qrm-keyed` adds a randomly keyed carrier. `--seed` fixes every random process, so runs repeat exactly. `cargo run --release -p thalweg-sim --example channel_cost` measures the simulator's CPU cost.

## License

GPL-2.0-or-later. See [LICENSE](LICENSE).

New dependencies must pass `cargo deny check`. Apache-2.0-only and GPL-3.0-only crates are not accepted. Hamlib is LGPL and is linked dynamically or used through rigctld.
