<h1><img src="brand/wordmark.svg" alt="FathomSDR" height="56"></h1>

Plan multiple virtual receivers inside one complex I/Q capture, and read timestamped I/Q recordings. This offline CLI checks channel placement, reports signed frequency offsets and summarizes SigMF recordings. Device capture, demodulation and a desktop UI are planned.

Part of the [Fathom suite](https://github.com/fathomradio/fathom). See the [architecture](docs/architecture.md), [roadmap](docs/roadmap.md) and [contribution workflow](CONTRIBUTING.md).

## Try it

Use stable Rust with Cargo. No network, radio or account is needed for the example.

```sh
cargo run --locked -q -p fathomsdr-cli -- plan 7100000 192000 6000 7074000:3000 7140000:6000
```

```text
RX 1 | offset -26000 Hz
RX 2 | offset +40000 Hz
```

The source is centered at 7.1 MHz with 192,000 complex samples per second and a 6 kHz guard at each edge. Supply each receiver as `center_hz:width_hz`. Both requested intervals fit within the usable 180 kHz. Run `fathomsdr --help` for the argument order. Invalid requests exit with code 2 and write diagnostics to stderr.

### Inspect a recording

```sh
cargo run --locked -q -p fathomsdr-cli -- inspect examples/two-captures.sigmf-meta
```

```text
cu8 | 48000 samples/s | 2 captures | 96 samples
capture 0 | sample 0 | 7074000 Hz | gain 20.0 dB | start | 64 samples | clipped 0
capture 1 | sample 64 | 7100000 Hz | gain 20.0 dB | discontinuity | 32 samples | clipped 3
```

Recordings use [SigMF](https://sigmf.org), as described in the [recording format](docs/architecture.md#recording-format). The synthetic example has a tone, then a retune one second later whose first three samples overload the converter. The data file is the metadata path ending in `.sigmf-data` unless you pass it as a second argument. The command rejects recordings that are truncated or missing a declared capture.

## Verify

Install rustfmt, Clippy and cargo-deny. Run these checks from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo deny check
```

Both crates are private to the workspace. [MIT license](LICENSE).
