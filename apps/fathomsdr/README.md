<h1><img src="brand/wordmark.svg" alt="FathomSDR" height="56"></h1>

Plan multiple virtual receivers inside one complex I/Q capture. This offline CLI checks channel placement and reports signed frequency offsets. Device capture, demodulation and a desktop UI are planned.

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

## Verify

Install rustfmt, Clippy and cargo-deny. Run these checks from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo deny check
```

Both crates are private to the workspace. [MIT license](LICENSE).
