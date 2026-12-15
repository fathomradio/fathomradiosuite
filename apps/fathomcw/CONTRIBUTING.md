# Contributing to Fathom

Fathom is a multi-channel CW decoder with a Rust core (native and WASM), a web UI, a Tauri desktop app and a Linux server. The maintainer reviews and merges every change. These rules apply to every pull request, whether you write it yourself or with a coding assistant.

## Workflow

- Work on a branch and open a pull request. Never push to `main`, force-push, or rewrite history.
- One topic per pull request. Keep it small enough to review, and split unrelated fixes.
- The repository is not rustfmt-clean. Run `cargo fmt` only on files you touch (for example `rustfmt --edition 2021 path/to/file.rs`), never on a whole crate or the workspace. Don't reformat code you didn't otherwise change.
- If a change touches decoding, audio capture, CAT or the telnet port, say so in the pull request title.

## Commits and pull request text

- Plain, production tone: what changed and why.
- No `Co-authored-by` or other trailers, no "Generated with" footers, and no links to chat sessions, in commits or pull request descriptions.
- The pull request description says what changed, why, how it was tested (commands and results), what hardware and OS it ran on, and what was not tested.

## Public-release style

- Comments describe what the code does. No internal notes, review-report codes, issue shorthand, or "this used to..." history.
- Don't name other software, products, people or teams in code, docs, UI text, tests, commits or pull requests, and don't compare Fathom with other products.
  Allowed names: Hamlib, rigctld, flrig, PSK Reporter, cty.dat and Master.scp (as file formats), radio model names, the `SKIMMER/...` telnet commands, OS audio and system names (PipeWire, PulseAudio, JACK, ALSA, Core Audio, WASAPI, WebKitGTK), and the languages, libraries and tools Fathom is built with.
- Callsigns: use only the fictional set in [`scripts/example-calls.txt`](scripts/example-calls.txt). N0CALL is in that set, and K1ABC is the only approved short call. A new example call, whatever its prefix, must have a four-letter suffix (for example K1AMXT or DL1AMXT); add it to the list. Test fixtures for a particular call shape go under "Call shapes the call checker must accept" instead. The example grid is FN31. Never use real calls (your own or the maintainer's included), and put no names, locations or other personal information anywhere in the repository. `scripts/check-example-calls.sh` enforces the call rules. It runs `scripts/check-example-calls.py`, so it needs `python3`. Run it before you open a pull request. No shape rule can guarantee a call is unissued, so if you have a Master.scp file, also run `scripts/check-example-calls.sh --master /path/to/MASTER.SCP`, which fails on any listed call found in it. Never add that file to the repository.

## Product rules

- **Privacy:** anything that talks to the internet (PSK Reporter, lookups, updates) is off by default and turned on by the user. No telemetry.
- **Network:** the telnet port and any server bind to 127.0.0.1 by default. The desktop browser page stays an opt-in toggle. Sharing on the LAN must be an explicit user choice.
- **Master.scp** is load-your-own. Never bundle or auto-download one.
- **Receive only:** never key or transmit the radio.
- **Radio and serial settings** (DTR, RTS, handshake, baud, CI-V address and so on) default to the Hamlib or driver default. Only pass a value the user explicitly chose. Forcing RTS off has broken CAT on a real radio.
- **Audio:** Linux is PipeWire-first but must keep working with PulseAudio, JACK and direct ALSA. macOS uses Core Audio. Windows is WASAPI only (no ASIO).
- **License:** Fathom is MIT. New dependencies must be MIT, Apache-2.0 or BSD-compatible. Hamlib is LGPL and linked dynamically; rigctld runs as a separate program. Keep third-party license files with any bundle that ships them, and any Windows release must attach the Hamlib source archive.

## Building

System libraries:

- **Linux (Debian/Ubuntu):** `sudo apt-get install -y libhamlib-dev pkg-config libasound2-dev libudev-dev libpipewire-0.3-dev libjack-jackd2-dev libclang-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev librsvg2-dev libayatana-appindicator3-dev`. The workspace tests alone need only the first four. AppImage bundles also need `patchelf` and `file`.
- **macOS:** `brew install hamlib pkg-config`.
- **Windows:** see "Desktop app" in the [README](README.md) for the Hamlib download.

The web UI and the desktop app need the WASM decoder package first:

```bash
cargo install wasm-bindgen-cli --version 0.2.100 --locked
./scripts/build-wasm.sh          # adds the wasm32-unknown-unknown target and writes web/src/pkg
```

Desktop app:

```bash
cargo install tauri-cli --version "^2"
./scripts/build-wasm.sh
(cd web && npm ci)
cd src-tauri && cargo tauri build   # runs `npm run build` in web/ itself
```

`scripts/build-desktop.sh` runs those three steps (`scripts\build-desktop.ps1` on Windows, which also fetches Hamlib and builds its import library). Use it after every pull, because `cargo tauri build` does not rebuild the WASM package and would ship the old decoder.

## Testing

CI is not running right now, so run these locally and paste the results in the pull request:

```bash
cargo test --workspace
(cd src-tauri && cargo test)
(cd web && node --experimental-strip-types --test *.test.ts)
(cd web && npx tsc --noEmit -p tsconfig.app.json)   # needs web/src/pkg from ./scripts/build-wasm.sh and npm ci
scripts/check-example-calls.sh
```

`npx tsc --noEmit -p .` in `web/` checks nothing, because `tsconfig.json` only holds project references. Use `tsconfig.app.json` as above.

- **Decoder changes:** run the bench before and after, and include both results:

  ```bash
  cargo run --release -p fathom-server -- bench --cpu
  ```

  For the code-practice recordings, run `scripts/fetch-practice.sh` once, then add `--practice`. Copy accuracy and false-spot counts must match or beat the baseline in [`bench/decoder.md`](bench/decoder.md). Don't tune fixtures or pick which call to test to improve the numbers; score across several calls and fade phases.
- **Hardware changes:** name the radio, OS, sound server and input used. Mark anything you couldn't test on real hardware as untested.
