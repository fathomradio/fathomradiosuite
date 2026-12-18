# Contributing to FathomModem

FathomModem is the lean HF data modem and TNC transport in the fathomradio suite, and a one-to-many broadcast file transfer program, written in Rust.

## Workflow

Find or open a tracking issue before starting. Cross-link related issues across repositories. Work on a topic branch from `main`. Keep each pull request focused and leave merging to the maintainer.

For a bug, reproduce the failure and add a regression test where practical. During development, run the smallest check that exercises the change. Review the diff and run the [pre-PR checks](#testing) before opening a pull request against `main`.

Use `Closes #N` for a completed issue or `Refs #N` for partial work. Describe the change and why it matters. List the OS, hardware, commands, results and anything untested. Update the issue as work changes and before handoff with decisions and reasons, the PR link, verification, blockers and remaining tasks.

Never push directly to `main`, force-push or rewrite history.

- Run `cargo fmt` before committing. The tree stays rustfmt-clean; `cargo fmt --all -- --check` must pass.
- If a change touches the PHY or modem, FEC, audio, CAT/PTT, or the host interface, say so in the pull request title.

## Suite

- [`fathomradio/fathom`](https://github.com/fathomradio/fathom) is the shared foundation: shared Rust crates, the shared UI, theme, and waterfall kit, `fathom-stationd`, and the canonical suite docs. Promote shared improvements to `fathomradio/fathom`. Keep a single implementation there.
- [`fathomradio/fathommodem`](https://github.com/fathomradio/fathommodem) (this repository) is the lean HF data modem and TNC transport. The crates are `fathommodem-dsp`, `fathommodem-fec`, `fathommodem-phy`, `fathommodem-link`, `fathommodem-broadcast`, `fathommodem-hostif`, `fathommodem-sim`, `fathommodem-rt`, `fathommodem-audio`, `fathommodem-rig`, and the `fathommodem` command-line tool. The host interface serves raw TCP: command on `8300`, data on `8301`, KISS on `8302`, and native JSON on `8303`. Operator keyboard chat, HF email UIs, and the full waterfall UX stay in [`fathomradio/fathomdigital`](https://github.com/fathomradio/fathomdigital).
- [`fathomradio/fathomcw`](https://github.com/fathomradio/fathomcw) is CW only: the skimmer and decoder, and the telnet spot server.
- [`fathomradio/fathomdigital`](https://github.com/fathomradio/fathomdigital) is the human-facing digital QSO and messaging modes.
- [`fathomradio/fathomlogger`](https://github.com/fathomradio/fathomlogger) is the system of record: SQLite with WAL and FTS5, lossless ADIF 3.1.x, awards, the spot aggregator, and the sync queue.

## Commits and pull request text

- Plain, production tone: what changed and why.
- No `Co-authored-by` or other trailers, no "Generated with" footers, and no links to chat sessions, in commits or pull request descriptions.

## Public-release style

- Comments describe what the code does. No internal notes, review-report codes, issue shorthand, or "this used to..." history.
- Keep references to external software generic. Describe keyboard-to-keyboard chat and HF email clients in those words. Standard protocol names, including `KISS` and `TCP`, are fine. Don't name other software, products, people or teams in code, docs, UI text, tests, commits or pull requests, and don't compare FathomModem with other products.
  Allowed names: Hamlib, rigctld, KISS, TCP, radio model names, OS audio and system names (PipeWire, PulseAudio, JACK, ALSA, Core Audio, WASAPI), the fathomradio repositories named above, and the languages, libraries and tools FathomModem is built with.
- Callsigns: use only the fictional set in [`scripts/example-calls.txt`](scripts/example-calls.txt). N0CALL is in that set, and K1ABC is the only approved short call. A new example call, whatever its prefix, must have a four-letter suffix (for example K1AMXT or DL1AMXT); add it to the list. The example grid is FN31. Never use a real call, and put no names, locations or other personal information anywhere in the repository. `scripts/check-example-calls.sh` enforces the call rules. It runs `scripts/check-example-calls.py`, so it needs `python3`. Run it before you open a pull request.

## Clean-room MIT and deny.toml

FathomModem is MIT. Implement behavior from published specifications and papers, and from the open on-air format, version 3, in [`docs/on-air-format.md`](docs/on-air-format.md). Any change to that format takes a new version number.

Reimplementing a feature that other modems also have is fine. Never copy code from another project. That includes GPL, LGPL, and proprietary source, and it includes permissively licensed code. A line-by-line translation counts as a copy.

No copyleft Rust crates. New dependencies must pass `cargo deny check`. The allow list in [`deny.toml`](deny.toml) is MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, and Unicode-3.0. Hamlib is linked dynamically or used through rigctld. Do not vendor it.

## Product rules

- **Privacy:** internet features are off by default. No telemetry.
- **Network:** the host interface binds to 127.0.0.1 by default. Sharing on the LAN must be an explicit user choice.
- **Part 97:** no encryption and no obscuring of content. Signatures are for authenticity only. Station identification is always sent in plain text. Stay within 2.8 kHz occupied bandwidth.
- **Transmit safety:** tests never key a radio. PTT runs only under an explicit user action. Preserve the PTT watchdog, the key guard, and the release on panic and on signal. A passive receive path never sends PTT and never sends the rigctl `t` command.
- **Radio and serial settings** (handshake, baud, address, and the related control lines) default to the Hamlib or driver default. Only pass a value the user explicitly chose.
- **Audio:** Linux is PipeWire-first but must keep working with PulseAudio, JACK and direct ALSA. macOS uses Core Audio. Windows uses WASAPI.
- **Raspberry Pi 5:** the default target is a Pi 5. When you change DSP, report the CPU cost.
- **License:** see [Clean-room MIT and deny.toml](#clean-room-mit-and-denytoml).

## Building

No system libraries are required to build and test the workspace. `rust-toolchain.toml` selects the stable Rust toolchain, including rustfmt and clippy.

Sound card support loads ALSA (`libasound.so.2`) at run time, so it is not needed to build; tests that use ALSA's `null` device are skipped where ALSA is missing. Radio control talks to Hamlib's `rigctld` as a separate program. The rigctld client and the push-to-talk rules are the shared `fathom-rig`, and their tests run in `fathomradio/fathom`. Install the Hamlib utilities from the OS when you work on CAT or PTT there: one test starts `rigctld` with Hamlib's dummy radio, which controls no hardware, and is skipped where `rigctld` is missing. The radio tests here use fake rigctld, fake audio devices, and a test station on the suite bus.

```bash
cargo build --workspace
cargo test --workspace
```

## Shared foundation

The shared crates come from `fathomradio/fathom` at one reviewed commit. `[workspace.dependencies]` in [Cargo.toml](Cargo.toml) pins it with `rev = "…"`, and CI checks out the same commit. When you move the pin, change every `rev` in `Cargo.toml` and the `ref` in [.github/workflows/ci.yml](.github/workflows/ci.yml) together, and record the new commit in the tracking issue.

`fathom-audio` is a dependency only on macOS and Windows. The Linux build and its tests do not pull a sound library; keep it that way (`cargo tree -i cpal -e normal,dev` prints nothing on Linux).

To build against a local checkout of `fathomradio/fathom`, override the pin on the command line and leave `Cargo.toml` unchanged:

```bash
cargo test --workspace --config 'patch."https://github.com/fathomradio/fathom".fathom-rig.path="../fathom/crates/fathom-rig"'
```

Add one `--config` per crate you are changing. A local override is for development only. A pull request moves the pin to a commit on `fathomradio/fathom` and never commits a `[patch]` section.

## Testing

[CI](.github/workflows/ci.yml) runs on pushes to `main` and manual dispatch. Preserve separate release triggers. Run these checks locally before opening a PR.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

`cargo deny check` needs cargo-deny. Install it with `cargo install cargo-deny --locked`. Also run `scripts/check-example-calls.sh`.

- **Modem and FEC changes** must include simulator bit-error rate and throughput before and after, once that harness exists. Don't tune the modem to the fixtures.
- **Hardware changes** name the radio, OS, sound server and input. Mark anything you could not test as untested.
