# Contributing to Fathom

Fathom is the shared foundation of the Fathom Ham Radio Suite. Changes here land in every app that depends on them. Follow this document for the suite boundaries, the license, the station rules, the shared UI, and the checks to run before a pull request.

## Boundaries

- `fathomradio/fathom` — this repository. Shared Rust crates, the shared UI, theme, and waterfall, `fathom-ipc`, `fathom-stationd`, and the canonical suite docs.
- `fathomradio/fathomcw` — CW only. Decoders, skimmers, and Morse tables stay there.
- `fathomradio/fathommodem` — the lean HF data modem and TNC transport. Raw TCP `8300` command, `8301` data, `8302` KISS, `8303` native JSON. Operator chat screens stay out of that repository and out of this one.
- `fathomradio/fathomdigital` — human-facing digital QSO and messaging modes.
- `fathomradio/fathomlogger` — the system of record. SQLite with WAL and FTS5. This repository's ADIF codec is the shared reader and writer; the log database stays in the logger.

Promote a pattern that more than one app needs. Leave a mode implementation in the app that operates it.

## Clean room

The license is MIT, `Copyright (c) 2026 FathomRadio contributors`.

Implement from published specifications, standards, and papers. Dependencies must satisfy [deny.toml](deny.toml) entirely from its allow list: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, Unicode-DFS-2016. A copyleft crate fails `cargo deny check`. Hamlib is LGPL-2.1-or-later. Load it dynamically or talk to a separate `rigctld`. Do not vendor it, and do not add it as a crate.

## Station and safety

- Bind listeners and CAT clients to loopback. `127.0.0.1` is the address the managed daemon uses.
- One process owns the rig and PTT. `fathom-stationd` is that process. An app that cannot reach it opens a standalone link and keeps receiving. An app that keys while the station is up asks for the PTT lease.
- Arm a PTT watchdog on every key. Hold the key in the RAII guard. Install the panic and signal release at startup so a fault or SIGINT or SIGTERM lets the transmitter go.
- Passive receive reads frequency and mode. It does not send PTT. It does not send the rigctl `t` command.
- Managed `rigctld` stays off unless the operator turns it on. When the daemon or the library is absent, open the standalone link and keep receiving.
- `fathom-pskreporter` stays off until the operator configures it. The suite sends no telemetry of its own.
- The audio callback pushes or pops `SpscRing` only. It takes no locks, allocates nothing, and decodes nothing.
- DSP stays suitable for a Raspberry Pi 5. A heavier DSP change should say what it costs.
- Tests key a fake radio on a loopback port. They do not key hardware.

## Shared UI

React 19, Vite 8, Tailwind CSS v4, IBM Plex Sans (400, 500, 600) and IBM Plex Mono (400, 500), Radix primitives, Lucide.

Themes, on `data-theme`:

| Theme | Attribute | Role |
| --- | --- | --- |
| System | `system` | Follows the OS light or dark setting and the OS accent. This is the selection apps apply at startup. |
| Deep | `deep` | The built-in dark tokens. They are also the `@theme` defaults. |
| Night | `night` | Red and dim, for a dark shack. |
| Daylight | `daylight` | High contrast for a bright room. |

Tokens: `--color-abyss`, `--color-panel`, `--color-line`, `--color-ink`, `--color-muted`, `--color-amber`, `--color-foam`. The page grid and the gap inside a control are 8 px. `:focus-visible` is a 2 px amber outline with a 1 px offset.

The waterfall history is one 8-bit texel per bin, a per-row dB range, and a 256-color palette. WebGL2 is the baseline. WebGPU is optional and uses that same layout. Palettes are the shared stops (`ocean`, `vivid`, `heat`, `gray`, `red`), storage key `fathom.palettes`.

## Callsigns and grids in the tree

Fixtures, tests, and docs use the fictional set: `N0CALL`, `K1ABC`, `K1AMXT`, `W1AMXY`, and grid `FN31`. The tree does not carry a real callsign, name, or location. `cty.dat` and `Master.scp` are loaded from files the operator supplies. The fixtures in this repository are short samples written here, not a country file and not a check-partial master.

`N0CALL` is accepted by the callsign parser. The spot uploader refuses it as the operator's own station, because that placeholder must not be published.

## Public-release style

Comments and operator-facing text say what the code does. They use the suite's own names. They do not name other applications, do not compare products, and do not keep review notes or chat links. Commit messages follow the same rule. Do not add a `Co-authored-by` trailer.

## Changes

1. Branch from `main`.
2. Keep the change inside the crate or package that owns the behavior.
3. Add or update tests for the behavior you change.
4. Run the local checks below.
5. Open a pull request against `main`. Describe what changed and paste the check results. CI on GitHub runs when the branch reaches `main`, and when someone starts the workflow by hand. It does not run on the pull request.

## Local verification

Install `pkg-config` and `libasound2-dev` (or the platform sound headers `cpal` needs) before the Rust checks.

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
npm ci
npm run typecheck
npm run build
```

`cargo deny` is not part of the Rust toolchain. Install it with `cargo install cargo-deny --locked` when it is missing.

Paste each command and its result in the pull request.

## GitHub-first workflow

All human contributors and AI agents must follow this workflow.

1. Before starting work, find or open a GitHub Issue in the relevant `fathomradio/*` repository. Track all work there, including bugs, feature requests, roadmap items, and handoffs between contributors or agents. Cross-link related issues when work spans repositories.
2. Link every pull request to its tracking issue in the PR description. Use `Refs #N` for partial work or `Closes #N` when merging the PR completes the issue.
3. Update the issue thread as work changes and before each handoff. Include current status, decisions and their rationale, blockers, and concrete next steps. Link relevant PRs and verification results so someone else can resume without private chat history.

Record active TODOs, architecture decisions, and handoff state in the issue or PR. Never leave them only in a local file or private chat. If details live in a PR, summarize them and link the PR from the issue.
