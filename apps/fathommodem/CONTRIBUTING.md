# Contributing to Thalweg

Thalweg is an open-source HF data modem and a one-to-many broadcast file transfer program, written in Rust. The maintainer reviews and merges every change. These rules apply to every pull request, whether you write it yourself or with a coding assistant.

## Workflow

- Work on a branch and open a pull request. Never push to `main`, force-push, or rewrite history.
- One topic per pull request. Keep it small enough to review, and split unrelated fixes.
- Run `cargo fmt` before committing. The tree stays rustfmt-clean; `cargo fmt --check` must pass.
- If a change touches the PHY or modem, FEC, audio, CAT/PTT, or the host interface, say so in the pull request title.

## Commits and pull request text

- Plain, production tone: what changed and why.
- No `Co-authored-by` or other trailers, no "Generated with" footers, and no links to chat sessions, in commits or pull request descriptions.
- The pull request description says what changed, why, how it was tested (commands and results), what hardware and OS it ran on, and what was not tested.

## Public-release style

- Comments describe what the code does. No internal notes, review-report codes, issue shorthand, or "this used to..." history.
- Don't name other software, products, people or teams in code, docs, UI text, tests, commits or pull requests, and don't compare Thalweg with other products.
  Allowed names: Hamlib, rigctld, KISS, radio model names, OS audio and system names (PipeWire, PulseAudio, JACK, ALSA, Core Audio, WASAPI), and the languages, libraries and tools Thalweg is built with.
- Reimplementing a feature that other modems also have is fine. Never copy code from another project, including permissively licensed code.
- Callsigns: use only the fictional set in [`scripts/example-calls.txt`](scripts/example-calls.txt). N0CALL is in that set, and K1ABC is the only approved short call. A new example call, whatever its prefix, must have a four-letter suffix (for example K1AMXT or DL1AMXT); add it to the list. The example grid is FN31. Never use a real call, and put no names, locations or other personal information anywhere in the repository. `scripts/check-example-calls.sh` enforces the call rules. It runs `scripts/check-example-calls.py`, so it needs `python3`. Run it before you open a pull request.

## Product rules

- **Privacy:** internet features are off by default. No telemetry.
- **Network:** servers and the host interface bind to 127.0.0.1 by default. Sharing on the LAN must be an explicit user choice.
- **Part 97:** no encryption and no obscuring of content. Signatures are for authenticity only. Station identification is always sent in plain text. Stay within 2.8 kHz occupied bandwidth.
- **Transmit safety:** tests never key a radio. PTT runs only under an explicit user action.
- **Radio and serial settings** (handshake, baud, address, and the related control lines) default to the Hamlib or driver default. Only pass a value the user explicitly chose.
- **Audio:** Linux is PipeWire-first but must keep working with PulseAudio, JACK and direct ALSA. macOS uses Core Audio. Windows uses WASAPI.
- **Raspberry Pi 5:** the default target is a Pi 5. When you change DSP, report the CPU cost.
- **License:** GPL-2.0-or-later. New dependencies must pass `cargo deny check`. Apache-2.0-only and GPL-3.0-only crates are rejected. A dual MIT OR Apache-2.0 crate is accepted under the MIT grant. Hamlib is LGPL and is linked dynamically or used through rigctld.

## Building

No system libraries are required to build and test the workspace. `rust-toolchain.toml` selects the stable Rust toolchain, including rustfmt and clippy.

Sound card support loads ALSA (`libasound.so.2`) at run time, so it is not needed to build; tests that use ALSA's `null` device are skipped where ALSA is missing. Radio control talks to Hamlib's `rigctld` as a separate program. Install the Hamlib utilities from the OS when you work on CAT or PTT: one test starts `rigctld` with Hamlib's dummy radio, which controls no hardware, and is skipped where `rigctld` is missing. Every other radio test uses a fake rigctld and fake audio devices.

```bash
cargo build --workspace
cargo test --workspace
```

## Testing

CI is not running, so run these locally and paste the results in the pull request:

```bash
cargo fmt --check
cargo clippy --workspace -- -D warnings
cargo test --workspace
cargo deny check
scripts/check-example-calls.sh
```

`cargo deny check` needs cargo-deny. Install it with `cargo install cargo-deny --locked`.

- **Modem and FEC changes** must include simulator bit-error rate and throughput before and after, once that harness exists. Don't tune the modem to the fixtures.
- **Hardware changes** name the radio, OS, sound server and input. Mark anything you could not test as untested.
