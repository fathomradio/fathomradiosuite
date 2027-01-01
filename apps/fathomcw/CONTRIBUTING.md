# Contributing to FathomCW

FathomCW covers the CW decoder and skimmer, telnet spot server, Linux listener, browser UI and desktop app.

## Workflow

1. Find or open a tracking issue before starting. Link related issues across repositories.
2. Branch from `main` and keep the PR focused on one topic. Never push directly to `main`, force-push or rewrite history. For a bug, reproduce it and add a regression test where practical. Run focused tests as you work.
3. Review the diff and run the [local checks](#testing). Open a pull request against `main` with `Closes #N` for completed work or `Refs #N` for partial work. Leave merging to the maintainer.
4. Explain what changed and why. Include commands, results, OS, hardware and untested areas in the PR. Keep the issue current through handoff. Link the PR and summarize results, decisions, reasons, blockers and remaining work so others can resume without chat history.

Format only touched Rust files with `rustfmt --edition 2021 path/to/file.rs`. Workspace formatting would modify unrelated files. Name any decoding, audio capture, CAT or telnet changes in the PR title.

## Suite

Keep CW here and other digital modes in `fathomdigital`. Modem transport belongs in `fathommodem`, logging in `fathomlogger`, and shared libraries, UI and station services in `fathom`. See the [suite map](https://github.com/fathomradio/fathom#suite).

## Commits and pull request text

Use plain language in commits and PRs. Omit trailers (including `Co-authored-by`), generated footers and chat links.

## Public-release style

- Comments describe what the code does. No internal notes, review-report codes, issue shorthand, or "this used to..." history.
- Public wording stays generic. Don't name other software, products, people or teams in code, docs, UI text, tests, commits or pull requests, and don't compare Fathom with other products.
  Allowed names: the fathomradio repositories in [Suite](#suite), Hamlib, rigctld, flrig, PSK Reporter, cty.dat and Master.scp (as file formats), radio model names, the `SKIMMER/...` telnet commands, OS audio and system names (PipeWire, PulseAudio, JACK, ALSA, Core Audio, WASAPI, WebKitGTK), and the languages, libraries and tools Fathom is built with.
- Callsigns: use only the fictional set in [`scripts/example-calls.txt`](scripts/example-calls.txt). N0CALL is in that set, and K1ABC is the only approved short call. A new example call, whatever its prefix, must have a four-letter suffix (for example K1AMXT or DL1AMXT); add it to the list. Test fixtures for a particular call shape go under "Call shapes the call checker must accept" instead. The example grid is FN31. Never use real calls (your own or the maintainer's included), and put no names, locations or other personal information anywhere in the repository. `scripts/check-example-calls.sh` enforces the call rules. It runs `scripts/check-example-calls.py`, so it needs `python3`. Run it before you open a pull request. No shape rule can guarantee a call is unissued, so if you have a Master.scp file, also run `scripts/check-example-calls.sh --master /path/to/MASTER.SCP`, which fails on any listed call found in it. Never add that file to the repository.

## Outside code

Fathom is GPL-2.0-or-later. Contributions are accepted under GPL-2.0-or-later.

Implement from published specifications and papers where they exist. You may also reuse, port or translate code from another project when its license lets us offer it under GPL-2.0-or-later: MIT, BSD, ISC, Zlib, Boost, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

- Read the license in the file itself, since one project can hold several.
- Keep its copyright lines and license notice in the file. Name the project, version and license there, and add it to [NOTICE.md](NOTICE.md).
- Say in the pull request what was taken and from where.
- Code under Apache-2.0 alone, or under version 3 of the GPL, alone or "or later", needs the maintainer's decision before it is copied. It would put the source of that app under version 3. A library under Apache-2.0 is fine as a dependency.
- Never use proprietary or leaked source, code without a license, or code under GPL-2.0-only.

Third-party dependencies must pass `cargo deny check`. [deny.toml](deny.toml) is the allow list: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, Unicode-DFS-2016, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

Hamlib is LGPL-2.1-or-later. Load it at runtime or talk to a separate `rigctld`, so that operators can replace it. Keep third-party license files with any bundle that ships them, and any Windows release must attach the Hamlib source archive.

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
crates/fathomcw-rig         CAT: Hamlib, rigctld, Kenwood TS-2000, and flrig XML-RPC
crates/fathom-wasm          the decoder built for the browser
crates/fathom-server        the listener: HTTP UI, telnet spots, sound card, rtl_tcp, SoapySDR
crates/fathom-telnet        the local telnet spot port, shared by the listener and the desktop app
crates/fathomcw-pskreporter CW spots for the shared PSK Reporter uploader, off unless the operator turns it on
crates/fathomcw-station     confirmed spots on the suite station bus, shared by the listener and the desktop app
web/                        the waterfall UI (React, Vite, Tailwind)
src-tauri/                  the desktop shell; excluded from the Cargo workspace
```

`cargo test --workspace` does not build `src-tauri`. The desktop shell is built with `cargo tauri`.

## Shared foundation

Cargo needs read access to the private `fathomradio/fathom` repository. If Git already has credentials, set `CARGO_NET_GIT_FETCH_WITH_CLI=true` to use them. CI uses `FATHOM_READ_TOKEN` for its checkout.

The shared crates come from `fathomradio/fathom` at one reviewed commit. `[workspace.dependencies]` in [Cargo.toml](Cargo.toml) pins `fathom-callsign`, `fathom-client`, `fathom-ipc`, and `fathom-pskreporter` with `rev = "…"`, and CI checks out the same commit in [.github/actions/foundation/action.yml](.github/actions/foundation/action.yml). When you move the pin, change every foundation `rev` in `Cargo.toml` and the `ref` in that action together, and record the commit in the tracking issue and [compatibility guide](https://github.com/fathomradio/fathom/blob/main/docs/compatibility.md#current-pin). `src-tauri` is outside the workspace and reaches the shared crates through its path dependencies.

The web UI uses `@fathom/theme`, `@fathom/ui` and `@fathom/waterfall` from the same commit. Buttons come from `@fathom/ui`, whose stylesheet is the app's only Tailwind entry. Make shared changes in `fathom` first.

`crates/fathomcw-rig` is the CW app's own CAT layer: the radio link, the band stack, QSY, the Hamlib model list and the managed rigctld. It is built on the shared `fathom-rig`, which supplies the XML-RPC (flrig) codec and the rigctld device and program rules. Move anything another app needs into `fathom-rig` first.

Run `npm run foundation` in `web/` before `npm ci`. It checks the root `.foundation/` checkout against the Cargo pin. If Git needs a separate authenticated clone on first setup, run these commands from the repository root with `REV` set to that pin.

```bash
git clone --no-checkout https://github.com/fathomradio/fathom.git .foundation
git -C .foundation checkout --detach "$REV"
```

For an existing checkout, inspect local edits before switching revisions. Rerun the foundation step to verify the pin.

To build against a local checkout of `fathomradio/fathom`, override the pin on the command line and leave `Cargo.toml` unchanged:

```bash
cargo test --workspace --config 'patch."https://github.com/fathomradio/fathom".fathom-pskreporter.path="../fathom/crates/fathom-pskreporter"'
```

Add one `--config` per crate you are changing. A local override is for development only. A pull request moves the pin to a commit on `fathomradio/fathom` and never commits a `[patch]` section.

The listener and the desktop app publish confirmed spots on the suite station bus (`crates/fathomcw-station`) when `fathom-stationd` answers on `127.0.0.1:7311`. When it does not, spots are dropped, the listener carries on, and the station is tried again after 30 seconds. The skimmer never keys a radio and never asks the station for a PTT lease.

## Building

Use stable Rust with Clippy and rustfmt. Linux workspace tests need `libhamlib-dev`, `pkg-config`, `libasound2-dev` and `libudev-dev`. On macOS use `brew install hamlib pkg-config`. For Windows see [Hamlib setup](#windows-x64-tests-with-hamlib).

Follow the [browser](README.md#browser-ui) or [desktop](README.md#desktop-app) build instructions for platform dependencies. For Linux AppImages also install `patchelf` and `file`. Rebuild WASM after pulling decoder changes. The desktop build scripts do this automatically. Running `cargo tauri build` alone can package a stale decoder.

## Testing

[CI](.github/workflows/ci.yml) runs on pushes to `main` and manual dispatch. Run these checks locally before opening a PR. The callsign check requires Python 3. The radio and listener tests use loopback sockets.

```bash
cargo test --workspace
cargo clippy
cargo deny check
scripts/check-example-calls.sh
```

`cargo deny check` needs cargo-deny. Install it with `cargo install cargo-deny --locked` when it is not already on the path. It reads [`deny.toml`](deny.toml).

With the SoapySDR library and a C++ compiler, also check the receivers behind it. The test builds a made-up driver and looks for no others:

```bash
cargo clippy -p fathom-server --all-targets --features soapy
cargo test -p fathom-server --features soapy --test soapy
```

When the change touches the desktop shell, the web UI, or the decoder, also run the checks for that area.

- **Desktop shell.** It needs the built page, with its list of licenses:

  ```bash
  (cd web && npm run build)
  (cd src-tauri && cargo test)
  ```

- **Web UI.** Run `(cd web && npm run foundation && npm ci)` before the tests. `npx tsc --noEmit -p .` in `web/` checks nothing, because `tsconfig.json` only holds project references. Use `tsconfig.app.json`:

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

### CI packaging

CI shares the Linux-built WASM decoder with web and desktop jobs. A push builds the Linux app. The macOS and Windows apps are built on the 1st and 15th of each month and when the workflow is started by hand. Pushes limited to `README.md`, `CONTRIBUTING.md`, `AGENTS.md` and Markdown under `docs/` skip desktop packaging when CI can compare revisions. Rust tests, the release server build, web checks and callsign validation still run. Use **Actions → CI → Run workflow** for a full build including Apple Silicon, Windows x64 and Linux x64. The [release workflow](.github/workflows/release-sources.yml) attaches Hamlib sources separately.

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
