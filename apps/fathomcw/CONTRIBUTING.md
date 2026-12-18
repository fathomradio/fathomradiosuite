# Contributing to Fathom

Fathom is the CW application in the fathomradio suite (`fathomradio/fathomcw`): a multi-channel CW decoder with a Rust core (native and WASM), a web UI, a Tauri desktop app, and a Linux listener. The maintainer reviews and merges every change. These rules apply to every pull request, whether you write it yourself or with a coding assistant.

## Suite

Five repositories. Keep the boundary: a change that belongs in another repository goes there.

- `fathomradio/fathom` — shared foundation. Shared Rust crates, the shared UI, theme, and waterfall kit, `fathom-stationd`, and the canonical suite docs.
- `fathomradio/fathomcw` — this repository. CW only: the multi-channel skimmer and decoder, the local telnet spot server, and the desktop shell. No non-CW digital modes here. CW stays out of `fathomradio/fathomdigital`.
- `fathomradio/fathommodem` — the lean HF data modem and TNC transport. Raw TCP on `8300` (command), `8301` (data), `8302` (KISS), and `8303` (native JSON). ARQ, HARQ, and fountain broadcast. No operator chat or email UI.
- `fathomradio/fathomdigital` — human-facing digital QSO and messaging modes: weak-signal, keyboard modes, SSTV, and FreeDV, plus the operator chat and email UI, over `fathommodem`'s `hostif`.
- `fathomradio/fathomlogger` — the system of record. SQLite with WAL and FTS5, lossless ADIF 3.1.x, awards, the spot aggregator, the sync queue, and a real-time worked-before and needed index.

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
- Public wording stays generic. Don't name other software, products, people or teams in code, docs, UI text, tests, commits or pull requests, and don't compare Fathom with other products.
  Allowed names: the fathomradio repositories in [Suite](#suite), Hamlib, rigctld, flrig, PSK Reporter, cty.dat and Master.scp (as file formats), radio model names, the `SKIMMER/...` telnet commands, OS audio and system names (PipeWire, PulseAudio, JACK, ALSA, Core Audio, WASAPI, WebKitGTK), and the languages, libraries and tools Fathom is built with.
- Callsigns: use only the fictional set in [`scripts/example-calls.txt`](scripts/example-calls.txt). N0CALL is in that set, and K1ABC is the only approved short call. A new example call, whatever its prefix, must have a four-letter suffix (for example K1AMXT or DL1AMXT); add it to the list. Test fixtures for a particular call shape go under "Call shapes the call checker must accept" instead. The example grid is FN31. Never use real calls (your own or the maintainer's included), and put no names, locations or other personal information anywhere in the repository. `scripts/check-example-calls.sh` enforces the call rules. It runs `scripts/check-example-calls.py`, so it needs `python3`. Run it before you open a pull request. No shape rule can guarantee a call is unissued, so if you have a Master.scp file, also run `scripts/check-example-calls.sh --master /path/to/MASTER.SCP`, which fails on any listed call found in it. Never add that file to the repository.

## Clean-room license

Fathom is MIT. Implement from published specifications and papers. Never copy GPL, LGPL, or proprietary source, including a line-by-line translation of it.

New Rust crates must be permissive. [`deny.toml`](deny.toml) is the allow list: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, and Unicode-DFS-2016. `cargo deny check` enforces it. Do not add a copyleft crate. The MPL-2.0 exceptions already named in `deny.toml` cover Symphonia (offline MP3, FLAC, and Ogg) and `serialport` (CAT serial ports) only. A new MPL, LGPL, or GPL crate fails the check.

Hamlib is LGPL-2.1-or-later and is not a Rust crate. Link it dynamically. `rigctld` runs as a separate program. Keep third-party license files with any bundle that ships them, and any Windows release must attach the Hamlib source archive.

## Shared UI

The desktop shell and the web UI use Tauri v2, React 19, Vite 8, Tailwind v4, IBM Plex Sans, IBM Plex Mono, Radix, and Lucide.

Themes are System, Deep (`data-theme="deep"`), Night, and Daylight.

The waterfall's baseline GPU path is WebGL2. WebGPU is an optional extra path. The picture must still draw on WebGL2.

An improvement the other suite applications should share — a crate, a theme token, the waterfall, a station client — goes into `fathomradio/fathom`. Do not leave a divergent copy in this repository.

## Product rules

- **Privacy:** `fathom-pskreporter` is strictly off by default. Anything else that talks to the internet (lookups, updates) is off until the operator turns it on. No telemetry.
- **Network:** the telnet spot port, the listener, and a managed `rigctld` bind to `127.0.0.1` only. The desktop app opens no web port. Browser access on the listener stays off until the operator turns it on, and that port is loopback too.
- **Master.scp** is load-your-own. Never bundle or auto-download one.
- **Passive receive:** never send PTT, and never send `rigctl t`, while Fathom is only listening. A transmission the operator started must have a PTT watchdog that drops the key if the session does not end it.
- **Managed rigctld** is off until the operator turns it on.
- **Standalone:** decoding, the waterfall, and the local telnet spot port keep working when `fathom-stationd` or `fathomlogger` is not running. A missing suite peer is a quiet fallback.
- **Radio and serial settings** (DTR, RTS, handshake, baud, CI-V address and so on) default to the Hamlib or driver default. Only pass a value the user explicitly chose. Forcing RTS off has broken CAT on a real radio.
- **Audio:** Linux is PipeWire-first but must keep working with PulseAudio, JACK and direct ALSA. macOS uses Core Audio. Windows is WASAPI only (no ASIO).
- **Raspberry Pi 5:** the listener's small-board target. A long unattended run has to stay usable on a Pi 5. When a change affects decoder or display cost, report the CPU use.

## Crate layout

```
crates/fathom-core          decoder, fists, offline file loader, WAV, cluster lines
crates/fathom-rig           CAT: Hamlib, rigctld, Kenwood TS-2000, and flrig XML-RPC
crates/fathom-wasm          the decoder built for the browser
crates/fathom-server        the listener: HTTP UI, telnet spots, sound card, rtl_tcp
crates/fathom-telnet        the local telnet spot port, shared by the listener and the desktop app
crates/fathomcw-pskreporter CW spots for the shared PSK Reporter uploader, off unless the operator turns it on
crates/fathomcw-station     confirmed spots on the suite station bus, shared by the listener and the desktop app
web/                        the waterfall UI (React, Vite, Tailwind)
src-tauri/                  the desktop shell; excluded from the Cargo workspace
```

`cargo test --workspace` does not build `src-tauri`. The desktop shell is built with `cargo tauri`.

## Shared foundation

The shared crates come from `fathomradio/fathom` at one reviewed commit. `[workspace.dependencies]` in [Cargo.toml](Cargo.toml) pins `fathom-callsign`, `fathom-client`, `fathom-ipc`, and `fathom-pskreporter` with `rev = "…"`, and CI checks out the same commit in [.github/actions/foundation/action.yml](.github/actions/foundation/action.yml). When you move the pin, change every `rev` in `Cargo.toml` and the `ref` in that action together, and record the new commit in the tracking issue. `src-tauri` is outside the workspace and reaches the shared crates through its path dependencies.

The web UI uses `@fathom/theme` and `@fathom/waterfall` from the same commit. `npm run foundation` in `web/` checks that commit out into `.foundation/` (it reads the `rev` from `Cargo.toml`), and `web/package.json` links the two packages from there. Run it before `npm ci`. A waterfall or theme change goes into `fathomradio/fathom` first; this repository does not keep its own copy.

`crates/fathom-rig` here is the CW app's own CAT crate (flrig, the band stack, QSY, the Hamlib model list). It is a different crate from the shared `fathom-rig` that `fathom-client` pulls in from git, and the two sit side by side in the dependency graph.

To build against a local checkout of `fathomradio/fathom`, override the pin on the command line and leave `Cargo.toml` unchanged:

```bash
cargo test --workspace --config 'patch."https://github.com/fathomradio/fathom".fathom-pskreporter.path="../fathom/crates/fathom-pskreporter"'
```

Add one `--config` per crate you are changing. A local override is for development only. A pull request moves the pin to a commit on `fathomradio/fathom` and never commits a `[patch]` section.

The listener and the desktop app publish confirmed spots on the suite station bus (`crates/fathomcw-station`) when `fathom-stationd` answers on `127.0.0.1:7311`. When it does not, spots are dropped, the listener carries on, and the station is tried again after 30 seconds. The skimmer never keys a radio and never asks the station for a PTT lease.

## Building

`rust-toolchain.toml` selects the stable toolchain, including rustfmt and clippy.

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
(cd web && npm run foundation && npm ci)
cd src-tauri && cargo tauri build   # runs `npm run build` in web/ itself
```

`scripts/build-desktop.sh` runs those three steps (`scripts\build-desktop.ps1` on Windows, which also fetches Hamlib and builds its import library). Use it after every pull, because `cargo tauri build` does not rebuild the WASM package and would ship the old decoder.

## Testing

CI builds the browser decoder once on Linux and shares it with the web
build and desktop jobs. Rust workspace tests, the release server build,
UI tests, the web build and callsign validation run on every push to main.
Changes limited to README.md, CONTRIBUTING.md, AGENTS.md and Markdown under
docs/ skip desktop packaging. When the previous revision is unavailable,
CI builds the packages. Use **Actions → CI → Run workflow** for a full build
including Apple Silicon, Windows x64 and Linux x64 regardless of changed files.

### Windows x64 tests with Hamlib

The rig tests link to Hamlib even when they use a simulated radio. A missing
`hamlib.lib` causes LNK1181 at link time. The DLLs must also be on `PATH`
when the tests start. Use an x64 Developer PowerShell for Visual Studio
with the C++ build tools. From a fresh checkout, run the following once.

```powershell
$archive = "hamlib-w64-4.7.2.zip"
$zip = Join-Path $env:TEMP $archive
Invoke-WebRequest "https://github.com/Hamlib/Hamlib/releases/download/4.7.2/$archive" -OutFile $zip
$expected = (Select-String -Path packaging/hamlib/sources.sha256 -SimpleMatch $archive).Line.Split(" ")[0]
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $expected) { throw "Hamlib checksum mismatch" }
Expand-Archive $zip -DestinationPath hamlib
$libDir = "hamlib/hamlib-w64-4.7.2/lib/msvc"
"LIBRARY libhamlib-4" | Set-Content "$libDir/hamlib.def" -Encoding ascii
Get-Content "$libDir/libhamlib-4.def" | Add-Content "$libDir/hamlib.def" -Encoding ascii
lib.exe /nologo /machine:x64 "/def:$libDir/hamlib.def" "/out:$libDir/hamlib.lib"
if ($LASTEXITCODE) { throw "Hamlib import library build failed" }
```

In each new PowerShell session, set the search paths before running Cargo.
Keep the generated library and the unpacked binaries out of Git.

```powershell
$hamlib = (Resolve-Path "hamlib/hamlib-w64-4.7.2").Path
$env:LIB = "$hamlib\lib\msvc;$env:LIB"
$env:PATH = "$hamlib\bin;$env:PATH"
cargo test --workspace
```


GitHub Actions CI runs only on a push to `main`, and when someone starts the workflow by hand (`workflow_dispatch`). It does not run on a pull request. The release workflow that attaches Hamlib source archives to a published release is unchanged.

Before you open a pull request, run these and paste the results:

```bash
cargo test --workspace
cargo clippy
cargo deny check
scripts/check-example-calls.sh
```

`cargo deny check` needs cargo-deny. Install it with `cargo install cargo-deny --locked` when it is not already on the path. It reads [`deny.toml`](deny.toml).

When the change touches the desktop shell, the web UI, or the decoder, also run the checks for that area.

- **Desktop shell:**

  ```bash
  (cd src-tauri && cargo test)
  ```

- **Web UI.** `npx tsc --noEmit -p .` in `web/` checks nothing, because `tsconfig.json` only holds project references. Use `tsconfig.app.json`:

  ```bash
  (cd web && node --experimental-strip-types --test *.test.ts)
  (cd web && npx tsc --noEmit -p tsconfig.app.json)   # needs web/src/pkg from ./scripts/build-wasm.sh and npm ci
  ```

- **Decoder changes:** run the bench before and after, and include both results:

  ```bash
  cargo run --release -p fathom-server -- bench --cpu
  ```

  For the code-practice recordings, run `scripts/fetch-practice.sh` once, then add `--practice`. Copy accuracy and false-spot counts must match or beat the baseline in [`bench/decoder.md`](bench/decoder.md). Don't tune fixtures or pick which call to test to improve the numbers; score across several calls and fade phases.
- **Hardware changes:** name the radio, OS, sound server and input used. Mark anything you couldn't test on real hardware as untested.

## GitHub-first workflow

All human contributors and AI agents must follow this workflow.

1. Before starting work, find or open a GitHub Issue in the relevant `fathomradio/*` repository. Track all work there, including bugs, feature requests, roadmap items, and handoffs between contributors or agents. Cross-link related issues when work spans repositories.
2. Link every pull request to its tracking issue in the PR description. Use `Refs #N` for partial work or `Closes #N` when merging the PR completes the issue.
3. Update the issue thread as work changes and before each handoff. Include current status, decisions and their rationale, blockers, and concrete next steps. Link relevant PRs and verification results so someone else can resume without private chat history.

Record active TODOs, architecture decisions, and handoff state in the issue or PR. Never leave them only in a local file or private chat. If details live in a PR, summarize them and link the PR from the issue.
