<h1><img src="brand/wordmark.svg" alt="FathomDigital" height="56"></h1>

[FathomDigital roadmap](docs/roadmap.md)

FathomDigital is the digital-modes application in the Fathom amateur-radio suite. The suite is four MIT-licensed Rust programs, plus a shared core, and they are meant to look and behave like one application: same window chrome, type, color, and waterfall.

- [Fathom](https://github.com/fathomradio/fathom) is the shared core.
- [FathomCW](https://github.com/fathomradio/fathomcw) is the CW skimmer. Morse stays there; this catalog does not grow a second CW mode.
- [FathomDigital](https://github.com/fathomradio/fathomdigital) is this repository: the keyboard, weak-signal, image, Winlink, and utility terminal.
- [FathomModem](https://github.com/fathomradio/fathommodem) is the open HF data modem.
- [FathomLogger](https://github.com/fathomradio/fathomlogger) is the local-first logbook.

**Development status.** The CLI prints the version and mode catalog. Keep it out of operator release bundles until the desktop app can decode contacts. Cargo publication of the catalog CLI is disabled. See the [mode roadmap](docs/modes-roadmap.md) for FT8, PSK31 and SSTV.

## Clean-room MIT

Implementation comes from published specifications, papers, and standards. Source from GPL and LGPL programs is not an input: not WSJT-X, JTDX, WSJT-Z, JS8Call, fldigi, QSSTV, or their test recordings. `deny.toml` rejects every crate whose license is outside this set:

`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`.

Closed waveforms are not reimplemented. VARA, PACTOR, CLOVER, and G-TOR are TCP bridges to a TNC the operator already runs. ARDOP, and the open modem that stands in for that class of HF data waveform, live in FathomModem. This repo owns the session.

## Architecture

- **Crates** with a hard edge between audio, DSP, FEC, modes, rig control, and the UI session. See [docs/architecture.md](docs/architecture.md).
- **Lock-free SPSC rings** between the audio callback and the DSP thread. The callback does not allocate, lock, or decode.
- **A Rayon worker pool** for simultaneous decoders. One `ModeDecoder` per worker. FFT scratch is allocated when the plan is built, not per column.
- **A GPU waterfall contract** shared with the rest of the suite: WebGL2 baseline, optional WebGPU, a ring texture, a 256-entry palette, overlays drawn above the texture. See [docs/shared-ui-spec.md](docs/shared-ui-spec.md).
- **CAT, FathomModem, and external TNCs** as typed endpoints. Loopback is the default. PTT changes only when a caller asks.

## Workspace

```text
crates/fathomdigital-core     traits, registry, waterfall column
crates/fathomdigital-dsp      Hann, FFT, Goertzel, worker pool
crates/fathomdigital-fec      CRC-16/ISO-HDLC, K=7 rate-1/2 Viterbi
crates/fathomdigital-audio    SPSC ring and capture/playback policy
crates/fathomdigital-rig      CAT, FathomModem TCP ports, TNC bridge
crates/fathomdigital-modes    catalog and the in-tree channel probe
crates/fathomdigital-server   loopback session API
crates/fathomdigital-wasm     catalog and one waterfall column for the browser
crates/fathomdigital-cli      `fathomdigital version` and `fathomdigital modes`
```

The only in-tree codec is the channel probe (`probe`). It is an aligned 1 kHz tone used to test the traits. It is not an on-air mode and it is not in the catalog.

## Build and test

Cargo needs read access to the private fathomradio/fathom repository for the pinned FEC library. With GitHub credentials configured in Git, set CARGO_NET_GIT_FETCH_WITH_CLI=true before building. CI uses FATHOM_READ_TOKEN for that checkout.

The toolchain file pins Rust 1.83.0, which is the minimum this workspace is known to build with. GitHub Actions runs those checks on a push to `main`. Run them locally before opening a pull request. The full bar is in [CONTRIBUTING.md](CONTRIBUTING.md).

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cargo run -p fathomdigital-cli -- modes
cargo run -p fathomdigital-server -- status
```

`cargo deny check` enforces `deny.toml` when [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) is installed.

Release builds use thin LTO and one codegen unit. Tests compile at `opt-level = 2`, matching FathomCW.

## Docs

- [docs/architecture.md](docs/architecture.md) — crate graph, audio path, scheduler, waterfall, rig and modem
- [docs/modes-roadmap.md](docs/modes-roadmap.md) — mode inventory, specifications, proprietary edges, phases, golden WAVs
- [docs/shared-ui-spec.md](docs/shared-ui-spec.md) — theme, type, window, waterfall, and the cross-suite parity rule
- [CONTRIBUTING.md](CONTRIBUTING.md) — contributor and agent rules

## License

MIT. See [LICENSE](LICENSE).
