# Contributing to FathomModem

FathomModem provides an HF data modem, TNC transport and one-to-many broadcast file transfer in Rust.

## Workflow

1. Find or open a tracking issue before starting. Link related issues across repositories.
2. Branch from `main` and keep the PR focused on one topic. Never push directly to `main`, force-push or rewrite history. For a bug, reproduce it and add a regression test where practical. Run focused tests as you work.
3. Review the diff and run the [local checks](#testing). Open a pull request against `main` with `Closes #N` for completed work or `Refs #N` for partial work. Leave merging to the maintainer.
4. Explain what changed and why. Include commands, results, OS, hardware and untested areas in the PR. Keep the issue current through handoff. Link the PR and summarize results, decisions, reasons, blockers and remaining work so others can resume without chat history.

Run `cargo fmt` before committing. Name any PHY, modem, FEC, audio, CAT/PTT or host interface changes in the PR title.

## Suite

Keep the [modem, simulator and host interface](README.md#crate-layout) here. The raw TCP ports are `8300` for commands, `8301` for data, `8302` for KISS and `8303` for native JSON.

Operator chat, HF email and the full waterfall UI belong in `fathomdigital`, CW in `fathomcw` and logs in `fathomlogger`. Promote shared libraries, UI and station services to `fathom`. See the [suite map](https://github.com/fathomradio/fathom#suite).

## Commits and pull request text

Use plain language in commits and PRs. Omit trailers (including `Co-authored-by`), generated footers and chat links.

## Public-release style

- Comments describe what the code does. No internal notes, review-report codes, issue shorthand, or "this used to..." history.
- Keep references to external software generic. Describe keyboard-to-keyboard chat and HF email clients in those words. Standard protocol names, including `KISS` and `TCP`, are fine. Don't name other software, products, people or teams in code, docs, UI text, tests, commits or pull requests, and don't compare FathomModem with other products.
  Allowed names: Hamlib, rigctld, KISS, TCP, radio model names, OS audio and system names (PipeWire, PulseAudio, JACK, ALSA, Core Audio, WASAPI), the fathomradio repositories named above, and the languages, libraries and tools FathomModem is built with.
- Callsigns: use only the fictional set in [`scripts/example-calls.txt`](scripts/example-calls.txt). N0CALL is in that set, and K1ABC is the only approved short call. A new example call, whatever its prefix, must have a four-letter suffix (for example K1AMXT or DL1AMXT); add it to the list. The example grid is FN31. Never use a real call, and put no names, locations or other personal information anywhere in the repository. `scripts/check-example-calls.sh` enforces the call rules. It runs `scripts/check-example-calls.py`, so it needs `python3`. Run it before you open a pull request.

## Outside code

FathomModem is GPL-2.0-or-later. Contributions are accepted under GPL-2.0-or-later.

Implement behavior from published specifications and papers, and from the open on-air format, version 3, in [`docs/on-air-format.md`](docs/on-air-format.md). Any change to that format takes a new version number.

You may also reuse, port or translate code from another project when its license lets us offer it under GPL-2.0-or-later: MIT, BSD, ISC, Zlib, Boost, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

- Read the license in the file itself, since one project can hold several.
- Keep its copyright lines and license notice in the file. Name the project, version and license there, and add it to [NOTICE.md](NOTICE.md).
- Say in the pull request what was taken and from where.
- Code under Apache-2.0 alone, or under version 3 of the GPL, alone or "or later", needs the maintainer's decision before it is copied. It would put the source of that app under version 3. A library under Apache-2.0 is fine as a dependency.
- Never use proprietary or leaked source, code without a license, or code under GPL-2.0-only.

Third-party dependencies must pass `cargo deny check`. [deny.toml](deny.toml) is the allow list: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later. Hamlib is LGPL-2.1-or-later. Load it at runtime or talk to a separate `rigctld`, so that operators can replace it.

## Product rules

- **Privacy:** internet features are off by default. No telemetry.
- **Network:** the host interface binds to 127.0.0.1 by default. Sharing on the LAN must be an explicit user choice.
- **Part 97:** no encryption and no obscuring of content. Signatures are for authenticity only. Station identification is always sent in plain text. Stay within 2.8 kHz to the points 26 dB down, which a test in `fathommodem-phy` checks. Every session, broadcast and message ends with the callsign, also when it is stopped early.
- **Transmit safety:** tests never key a radio. PTT runs only under an explicit user action. Preserve the PTT watchdog, the key guard, and the release on panic and on signal. A passive receive path never sends PTT and never sends the rigctl `t` command.
- **Radio and serial settings** (handshake, baud, address, and the related control lines) default to the Hamlib or driver default. Only pass a value the user explicitly chose.
- **Audio:** Linux is PipeWire-first but must keep working with PulseAudio, JACK and direct ALSA. macOS uses Core Audio. Windows uses WASAPI.
- **Raspberry Pi 5:** the default target is a Pi 5. When you change DSP, report the CPU cost.
- **License:** see [Outside code](#outside-code).

## Building

On Linux, building and testing the workspace requires no extra audio libraries. `rust-toolchain.toml` selects the stable Rust toolchain, including rustfmt and clippy.

Sound card support loads ALSA (`libasound.so.2`) at run time, so it is not needed to build; tests that use ALSA's `null` device are skipped where ALSA is missing. Radio control talks to Hamlib's `rigctld` as a separate program. The rigctld client and the push-to-talk rules are the shared `fathom-rig`, and their tests run in `fathomradio/fathom`. Install the Hamlib utilities from the OS when you work on CAT or PTT there: one test starts `rigctld` with Hamlib's dummy radio, which controls no hardware, and is skipped where `rigctld` is missing. The radio tests here use fake rigctld, fake audio devices, and a test station on the suite bus.

```bash
cargo build --workspace
cargo test --workspace
```

## Shared foundation

Cargo needs read access to the private `fathomradio/fathom` repository. If Git already has credentials, set `CARGO_NET_GIT_FETCH_WITH_CLI=true` to use them. CI uses `FATHOM_READ_TOKEN` for its checkout.

The shared crates come from `fathomradio/fathom` at one reviewed commit. `[workspace.dependencies]` in [Cargo.toml](Cargo.toml) pins it with `rev = "…"`, and CI checks out the same commit. When you move the pin, change every foundation `rev` in `Cargo.toml` and the `ref` in [.github/workflows/ci.yml](.github/workflows/ci.yml) together, and record the commit in the tracking issue and [compatibility guide](https://github.com/fathomradio/fathom/blob/main/docs/compatibility.md#current-pin).

`fathom-audio` is a dependency only on macOS and Windows. The Linux build and its tests do not pull a sound library; keep it that way (`cargo tree -i cpal -e normal,dev` prints nothing on Linux).

To build against a local checkout of `fathomradio/fathom`, override the pin on the command line and leave `Cargo.toml` unchanged:

```bash
cargo test --workspace --config 'patch."https://github.com/fathomradio/fathom".fathom-rig.path="../fathom/crates/fathom-rig"'
```

Add one `--config` per crate you are changing. A local override is for development only. A pull request moves the pin to a commit on `fathomradio/fathom` and never commits a `[patch]` section.

## Testing

[CI](.github/workflows/ci.yml) runs on pushes to `main` and manual dispatch. Keep these CI triggers separate from release triggers. The simulator and host interface tests need loopback sockets. Run these checks locally before opening a PR.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
scripts/check-example-calls.sh
```

Run the workspace tests separately from `fathom-suitecheck`. The `rigctld_must_answer` test expects no station listening on `127.0.0.1:7311`. If that port is busy, use an isolated test environment.

Use Python 3 for the callsign check. To match CI, install cargo-deny with `cargo install cargo-deny --version 0.22.3 --locked`.

- **Modem and FEC changes** require before and after bit-error rates and throughput from the [simulator](README.md#simulator). Use the same seed, channel and SNR points. Avoid tuning to the fixtures.
- **Hardware changes** name the radio, OS, sound server and input. Mark anything you could not test as untested.
