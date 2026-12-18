# Contributing to FathomLogger

FathomLogger is the system of record and the shack command center in the Fathom Ham Radio Suite. The Rust workspace is the logbook engine. The desktop shell will be the same Tauri, React, and Tailwind stack as the rest of the suite, under the contract in [docs/shared-ui-spec.md](docs/shared-ui-spec.md).

The maintainer reviews and merges every change. These rules apply to every pull request, whether you write it yourself or with a coding agent.

## Suite

The suite is five MIT repositories in the `fathomradio` organization. Stay inside this repository's boundary.

| Repository | Owns |
| --- | --- |
| [fathomradio/fathom](https://github.com/fathomradio/fathom) | Shared foundation: shared Rust crates, the shared UI, theme, and waterfall kit, `fathom-stationd`, and the canonical suite docs. |
| [fathomradio/fathomlogger](https://github.com/fathomradio/fathomlogger) | This repository. The log and the shack command center. |
| [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw) | Operating app. CW. |
| [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem) | Operating app. HF data modem. |
| [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital) | Operating app. Digital modes. |

FathomLogger owns the SQLite log (WAL and FTS5) behind `spawn_logbook`; lossless ADIF 3.1.x that dual-writes POTA as `SIG` / `SIG_INFO` and as `POTA_REF` / `MY_POTA_REF`; awards; the spot aggregator; the sync queue; the WSJT-X UDP codec; and the real-time worked-before and needed index.

DSP, modems, and decoders do not live here. They belong to [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw), [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem), and [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital). Shared crates, the theme and waterfall kit, `fathom-stationd`, and the canonical suite docs belong to [fathomradio/fathom](https://github.com/fathomradio/fathom). Do not copy those into this tree, and do not start a second implementation of them here.

## Workflow

- Work on a branch and open a pull request. Never push to `main`, force-push, or rewrite history.
- One topic per pull request. Keep it small enough to review, and split unrelated fixes.
- This repository is rustfmt-clean. Format with `cargo fmt --all` and check with `cargo fmt --all -- --check` before opening a pull request.
- A change to ADIF, the SQLite schema, contest scoring, sync, or the suite bus should say so in the pull request title.
- GitHub Actions runs only on a push to `main`, and when someone starts it by hand. A pull request does not run CI. The local commands in [Local verification](#local-verification) are the gate.

## Commits and pull request text

- Plain, production tone: what changed and why.
- No `Co-authored-by` or other trailers, no "Generated with" footers, and no links to chat sessions, in commits or pull request descriptions.
- The pull request description says what changed, why, how it was tested (commands and results), what OS it ran on, and what was not tested.

## Public-release style

- Comments and docs describe what the code does, in generic public-release wording. No internal notes, review-report codes, station nicknames, or "this used to..." history.
- Do not put real callsigns, names, addresses, or station locations in the repository. Use the fictional set below. The example grid is `FN31`.

### Fictional callsigns

`N0CALL`, `K1ABC`, `K1AMXT`, `W1AMXY`.

A new example, whatever its prefix, needs a four-letter suffix (for example `K1AMXR` or `DL1AMXT`). One- and two-letter suffixes are reserved for a call-shape test that says it is a shape test.

## Clean-room MIT

FathomLogger is MIT. Write the logbook, ADIF, Cabrillo, award math, and the WSJT-X UDP codec from published specifications. Do not copy, translate, or vendor source, headers, or tables from a GPL or LGPL program.

New dependencies must pass [deny.toml](deny.toml). The allow list is MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, and Unicode-DFS-2016. GPL and LGPL crates are rejected because they are not on that list. Run `cargo deny check` when you add or upgrade a crate, and again before you open a pull request.

## Shared UI

FathomLogger, FathomCW, FathomDigital, and FathomModem share one visual language, documented in [docs/shared-ui-spec.md](docs/shared-ui-spec.md). The themes are System, Deep (`data-theme="deep"`), Night, and Daylight. System is the default. The logger dev server is `127.0.0.1:43120`.

When a better pattern shows up in any of the four — a token, a control, a keyboard shortcut, a window behavior — all four adopt it. Update the spec in the same change as the logger, and call out the follow-up for the other apps in the pull request. Do not fork a logger-only theme.

## Station, safety, and Raspberry Pi 5

The station computer includes a Raspberry Pi 5. The logger has to run there on its own.

- **Loopback only.** Listeners, the dev server, and the suite bus bind to `127.0.0.1`. They do not bind a LAN address or `0.0.0.0`.
- **Standalone fallback.** Logging, search, and ADIF import and export work when `fathom-stationd` and the other suite apps are absent. A missing peer is a quiet status, not a failed start.
- **One owner of the rig and PTT.** One process on the machine owns the radio. FathomLogger displays frequency and mode from that owner and sends QSY as a request. It does not open a COM port another Fathom process already owns, and it does not key the radio.
- **Public wording.** Operator-facing text, comments, and docs stay generic. No real station identity in the tree.

## Product rules

- **Privacy.** LoTW, QRZ Logbook, ClubLog, eQSL, POTA uploads, spot sources, and callsign lookup are off until the operator enables that target. No telemetry.
- **Radio.** Serial line settings follow the radio's driver defaults unless the operator set them.
- **Log.** SQLite on disk is the source of truth. `spawn_logbook` owns the connection. Import and export keep every ADIF field, including application-defined and user-defined fields.

## Shared foundation

The shared crates come from `fathomradio/fathom` at one reviewed commit. `[workspace.dependencies]` in [Cargo.toml](Cargo.toml) pins it with `rev = "…"`, and CI checks out the same commit. When you move the pin, change every `rev` in `Cargo.toml` and the `ref` in [.github/workflows/ci.yml](.github/workflows/ci.yml) together, and record the new commit in the tracking issue.

To build against a local checkout of `fathomradio/fathom`, override the pin on the command line and leave `Cargo.toml` unchanged:

```bash
cargo test --workspace --config 'patch."https://github.com/fathomradio/fathom".fathom-ipc.path="../fathom/crates/fathom-ipc"'
```

Add one `--config` per crate you are changing. A local override is for development only. A pull request moves the pin to a commit on `fathomradio/fathom` and never commits a `[patch]` section.

## Local verification

CI does not run on pull requests. Before you open a pull request, run all four of these on the machine you changed and paste the results:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

Rust 1.89 or newer, as pinned in [rust-toolchain.toml](rust-toolchain.toml). The SQLite crate builds its own library, so a C compiler is required. No system SQLite and no network services are required to test. On this toolchain, install cargo-deny with `cargo install cargo-deny --version 0.17.0 --locked` when it is not already on the machine. Newer cargo-deny releases need a newer Rust than [rust-toolchain.toml](rust-toolchain.toml) pins.

The `fathomlogger` binary checks ADIF, writes Cabrillo, and validates a QSO:

```bash
cargo run -p fathomlogger-cli -- version
cargo run -p fathomlogger-cli -- help
```

The desktop shell, when it exists, is built with `cargo tauri`, not `cargo test --workspace`.

## Testing

- **ADIF.** A round trip must keep application-defined and user-defined fields, and the original text of a field whose value did not change. POTA stays lossless in both `SIG` / `SIG_INFO` and `POTA_REF` / `MY_POTA_REF`.
- **Storage.** New schema changes get a new migration. The WAL test must still see `journal_mode=wal`.
- **Scoring.** Contest dupes and award credits need a fixture QSO, not a hand-waved total.
- **Sync.** Queue tests drive a fake clock. Do not sleep on wall time.
- **Calls.** Fixtures use the fictional set above.

## GitHub-first workflow

All human contributors and AI agents must follow this workflow.

1. Before starting work, find or open a GitHub Issue in the relevant `fathomradio/*` repository. Track all work there, including bugs, feature requests, roadmap items, and handoffs between contributors or agents. Cross-link related issues when work spans repositories.
2. Link every pull request to its tracking issue in the PR description. Use `Refs #N` for partial work or `Closes #N` when merging the PR completes the issue.
3. Update the issue thread as work changes and before each handoff. Include current status, decisions and their rationale, blockers, and concrete next steps. Link relevant PRs and verification results so someone else can resume without private chat history.

Record active TODOs, architecture decisions, and handoff state in the issue or PR. Never leave them only in a local file or private chat. If details live in a PR, summarize them and link the PR from the issue.
