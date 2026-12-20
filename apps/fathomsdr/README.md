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

### Scan memories

```sh
cargo run --locked -q -p fathomsdr-cli -- scan examples/scan-net.sigmf-meta 7094000:3000:am 7100000:3000:am 7106000:3000:am --hang 0.5 --tunes
```

```text
24000 samples/s | 3 memories | dwell 0.15 s | hang 0.5 s | open 8.0 dB, close 5.0 dB
0.000 s | tune RX 1 7094000 Hz AM 3000 Hz
0.164 s | tune RX 2 7100000 Hz AM 3000 Hz
0.329 s | tune RX 3 7106000 Hz AM 3000 Hz
0.493 s | tune RX 1 7094000 Hz AM 3000 Hz
0.658 s | tune RX 2 7100000 Hz AM 3000 Hz
0.822 s | tune RX 3 7106000 Hz AM 3000 Hz
0.847 s | open RX 3 7106000 Hz AM 3000 Hz | SNR 18.9 dB
1.227 s | close RX 3
1.727 s | tune RX 1 7094000 Hz AM 3000 Hz
1.891 s | tune RX 2 7100000 Hz AM 3000 Hz
end 2.000 s | 8 tunes | 0.38 s of audio
```

Each memory is `FREQ_HZ:WIDTH_HZ:MODE`, where the mode is `am`, `fm`, `usb`, `lsb` or `cw`. The scanner listens on each memory for the dwell, stops when a signal rises 8 dB over the measured noise floor, and moves on once the signal has been gone for the hang time. The synthetic recording holds noise and an AM carrier on 7.106 MHz from 0.5 to 1.2 s. The scan had just left that memory when the carrier came up, so it stops on the next visit. `--tunes` lists every stop; without it only openings, closings and skipped memories are printed. `--dwell`, `--open` and `--close` change the other settings. A memory outside the recording's bandwidth is reported once and skipped. See [detection and scanning](docs/architecture.md#detection-and-scanning).

Add a Maidenhead grid as a fourth field, such as `7106000:3000:am:FN31`, to place a memory on the map. With `--publish [127.0.0.1:7311]` the scan sends each opening on a memory with a grid to `fathom-stationd` as an `sdr` map observation, then prints how many it sent. Memories without a grid are never published, the station address must be on loopback, and publishing sends nothing to a radio. A station older than API 1.4 refuses the hello and the scan still prints its report.

## Verify

Install rustfmt, Clippy and cargo-deny. Run these checks from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo deny check
```

Both crates are private to the workspace. [MIT license](LICENSE).
