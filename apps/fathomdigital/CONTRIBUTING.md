# Contributing to FathomDigital

FathomDigital is the human-facing digital QSO and messaging application in the [fathomradio](https://github.com/fathomradio) suite.

## Workflow

1. Find or open a tracking issue before starting. Link related issues across repositories.
2. Branch from `main` and keep the PR focused on one topic. Never push directly to `main`, force-push or rewrite history. For a bug, reproduce it and add a regression test where practical. Run focused tests as you work.
3. Review the diff and run the [local checks](#local-verification). Open a pull request against `main` with `Closes #N` for completed work or `Refs #N` for partial work. Leave merging to the maintainer.
4. Explain what changed and why. Include commands, results, OS, hardware and untested areas in the PR. Keep the issue current through handoff. Link the PR and summarize results, decisions, reasons, blockers and remaining work so others can resume without chat history.

Leave unrelated files alone. Name the affected mode, audio path or UI contract in the PR title.

## Suite boundaries

FathomDigital owns weak-signal and keyboard modes, SSTV, FreeDV, operator chat and HF email sessions. FathomModem owns ARDOP and the open HF data modem. Use its raw TCP interface on `127.0.0.1` with `8300` for commands, `8301` for data, `8302` for KISS and `8303` for newline-delimited JSON.

Keep all CW code, catalog entries and Morse tables in FathomCW. FathomLogger owns completed contacts and ADIF storage. If the logger is down, keep decoding without creating a second log. See the [suite map](https://github.com/fathomradio/fathom#suite).

## Commits and pull request text

Use plain language in commits and PRs. Omit trailers (including `Co-authored-by`), generated footers and chat links.

## Outside code

FathomDigital is GPL-2.0-or-later. Contributions are accepted under GPL-2.0-or-later.

Implement modes from published specifications, papers, and standards where they exist: a protocol paper, an ITU or MIL standard, a TAPR specification, or an author's own protocol description. Say which document or program you used in the mode's module docs and in the pull request.

You may also reuse, port or translate code from another project when its license lets us offer it under GPL-2.0-or-later: MIT, BSD, ISC, Zlib, Boost, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

- Read the license in the file itself, since one project can hold several.
- Keep its copyright lines and license notice in the file. Name the project, version and license there, and add it to [NOTICE.md](NOTICE.md).
- Say in the pull request what was taken and from where.
- Code under Apache-2.0 alone, or under version 3 of the GPL, alone or "or later", needs the maintainer's decision before it is copied. It would put the source of that app under version 3. A library under Apache-2.0 is fine as a dependency.
- Never use proprietary or leaked source, code without a license, or code under GPL-2.0-only.

The same rules hold for test recordings, fonts and lookup tables. fldigi is under version 3 or later, so its code needs that decision. Check the files of WSJT-X, JTDX, WSJT-Z, JS8Call and QSSTV the same way before you use them.

Proprietary modem implementations are not inputs. VARA, PACTOR, CLOVER, and G-TOR are closed. They stay external TNC bridges in `fathomdigital-rig`. A mode that exists only as a menu entry in a closed program, with no public specification or usable source, does not get a catalog row.

Third-party dependencies must pass `cargo deny check`. [deny.toml](deny.toml) is the allow list: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

Hamlib is LGPL-2.1-or-later. Load it at runtime or talk to a separate `rigctld`, so that operators can replace it.

## Shared UI and cross-suite improvements

The [desktop shell](docs/architecture.md#desktop-shell) uses the suite stack.

- Tauri v2, React 19, Vite 8, Tailwind CSS v4
- IBM Plex Sans and IBM Plex Mono
- Radix primitives and Lucide icons

Themes are System, Deep (`data-theme="deep"`), Night, and Daylight. Token notes for this app are in [docs/shared-ui-spec.md](docs/shared-ui-spec.md).

The GPU waterfall baseline is WebGL2. WebGPU is optional. A software GL rasterizer (llvmpipe and the same class of CPU rasterizer) fails the GPU probe, and the column is drawn on the CPU. One waterfall design serves the suite.

A better DSP primitive, waterfall shader, theme token, or chrome convention is a suite change. Promote it into [`fathomradio/fathom`](https://github.com/fathomradio/fathom), which owns the shared kit and the canonical suite docs. Update the note in this repository in the same change, and name the follow-up. Ship one look across the suite.

## Station, safety, and Raspberry Pi 5

- **Loopback.** Sockets bind `127.0.0.1` only. `0.0.0.0` and LAN addresses are not bind addresses.
- **PTT watchdog.** A transmission arms a watchdog that drops PTT if the transmit path stalls or does not finish. PTT changes only after the operator has started that transmission.
- **Passive receive.** Passive RX never sends PTT or the rigctl `t` query. Never bypass a refused station lease. Selecting a mode, decoding, and drawing the waterfall leave the radio unkeyed. The channel probe is an in-tree test tone, and it stays off the air.
- **Spotting.** `fathom-pskreporter` is strictly off by default. Internet spotting, callsign lookups, Winlink network access, and updates stay off until the operator turns that feature on. The app sends no telemetry.
- **Standalone.** When `fathom-stationd` or `fathomlogger` is not running, decoding and the operator UI stay up. A missing station service or logbook is a degraded mode.
- **Raspberry Pi 5.** A Pi 5 is a target machine. A DSP change reports CPU cost in the pull request.
- **Audio.** Linux is PipeWire first and still works with PulseAudio, JACK, and ALSA. macOS uses Core Audio. Windows uses WASAPI shared mode.

## Public-release style

Comments say what the code does. They carry no review history, issue shorthand, or a story of an earlier implementation.

Operator-facing text, release notes, and UI copy use generic wording. They do not name other products, people, or teams, and they do not compare FathomDigital with another program. The section on outside code names other programs only to say how their code may be used. Credit for reused code is always given by name.

Fixtures use `N0CALL` and grid `FN31`. Where a message needs a second call, or one that fits the usual pattern, use the made-up `K1ABC` and `K1ABD`. The repository holds no real callsigns, names, street addresses, or coordinates.

## Crate layout

See the [crate graph and responsibilities](docs/architecture.md#crate-graph) before moving code across the audio, DSP, FEC, rig or mode boundaries.

The audio callback only pushes or pops a lock-free ring. That thread takes no locks, does no allocation, and does no decoding.

RTTY is the first catalog codec in the tree. The channel probe (`probe`) is an aligned tone used to test the traits. It stays out of the catalog and off the air.

## Shared foundation

Cargo needs read access to the private `fathomradio/fathom` repository. If Git already has credentials, set `CARGO_NET_GIT_FETCH_WITH_CLI=true` to use them. CI uses `FATHOM_READ_TOKEN` for its checkout.

The shared crates come from `fathomradio/fathom` at one reviewed commit. `[workspace.dependencies]` in [Cargo.toml](Cargo.toml) pins it with `rev = "…"`, and CI checks out the same commit. When you move the pin, change every foundation `rev` in `Cargo.toml` and the `ref` in [.github/workflows/ci.yml](.github/workflows/ci.yml) together, and record the commit in the tracking issue and [compatibility guide](https://github.com/fathomradio/fathom/blob/main/docs/compatibility.md#current-pin).

On Linux, `fathom-audio` builds `cpal`, which needs the ALSA headers: `sudo apt-get install pkg-config libasound2-dev`.

To build against a local checkout of `fathomradio/fathom`, override the pin on the command line and leave `Cargo.toml` unchanged:

```bash
cargo test --workspace --config 'patch."https://github.com/fathomradio/fathom".fathom-rig.path="../fathom/crates/fathom-rig"'
```

Add one `--config` per crate you are changing. A local override is for development only. A pull request moves the pin to a commit on `fathomradio/fathom` and never commits a `[patch]` section.

## Local verification

[CI](.github/workflows/ci.yml) runs on pushes to `main` and manual dispatch. Run these checks locally before opening a PR. The station tests use loopback sockets.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

The page needs Node 24. The shell in `src-tauri/` is a separate Cargo workspace. On Linux it needs the WebKitGTK headers: `sudo apt-get install libwebkit2gtk-4.1-dev libssl-dev`.

```bash
npm run foundation   # checks out the pinned shared UI into .foundation
npm ci
npm run typecheck && npm run lint && npm test && npm run build
cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo deny check
```

`npm run foundation` reads the pin from `Cargo.toml`.

`cargo deny check` needs cargo-deny. Install it with `cargo install cargo-deny --locked`. [rust-toolchain.toml](rust-toolchain.toml) pins Rust 1.97.0.

- A new codec ships with a golden WAV under `crates/fathomdigital-modes/tests/vectors/`, generated by this tree's encoder, plus a text file of the expected decode. A recording from another project follows the [rules for outside code](#outside-code).
- A second check, when you have one, is audio you recorded yourself or audio from an independent generator. The expected text is the message you sent.
- DSP changes that can get slower run the `fathomdigital-dsp` bench (`cargo bench -p fathomdigital-dsp`) and paste before and after in the pull request. Report Pi 5 CPU cost when that machine is on the bench. Otherwise mark it "not tested".
- `nominal_bandwidth_hz` in the catalog is a waterfall width. Replace it when the tone table lands and a test locks the number.
