# Instructions for coding assistants

FathomLogger is the system of record and the shack command center in the MIT-licensed Fathom Ham Radio Suite.

The suite is five repositories:

- [fathomradio/fathom](https://github.com/fathomradio/fathom) — shared foundation: shared Rust crates, the shared UI, theme, and waterfall kit, `fathom-stationd`, and the canonical suite docs.
- [fathomradio/fathomlogger](https://github.com/fathomradio/fathomlogger) — this repository.
- [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw), [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem), and [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital) — the three operating apps.

This repository owns the SQLite log (WAL and FTS5) behind `spawn_logbook`, lossless ADIF 3.1.x that dual-writes POTA `SIG` / `SIG_INFO` and `POTA_REF` / `MY_POTA_REF`, awards, the spot aggregator, the sync queue, the WSJT-X UDP codec, and the real-time worked-before and needed index. DSP, modems, and decoders belong in the operating apps. Do not add them here, and do not copy shared crates, the theme kit, or `fathom-stationd` out of `fathomradio/fathom`.

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for workflow, commit and pull request text, licensing, station rules, and the local verification commands. Read these before changing behavior:

- [docs/architecture.md](docs/architecture.md) — crate graph, SQLite model, sync queue, contest and award engines, spot aggregator, suite IPC.
- [docs/shared-ui-spec.md](docs/shared-ui-spec.md) — theming, windowing, and keyboard-first logging. The desktop shell is specified here and is not in the tree yet.
- [docs/roadmap.md](docs/roadmap.md) — what is scaffolded and what comes next.

## Product rules

- The log is the operator's. SQLite on disk is the source of truth. Network sync, spot sources, and callsign lookup stay off until the operator turns that target on.
- Listeners, the dev server, and the suite bus bind to `127.0.0.1` only. The logger dev server is `127.0.0.1:43120`.
- The logger still starts and logs when `fathom-stationd` and the other suite apps are down.
- One process owns the rig and PTT. This process does not open a COM port another Fathom app already owns, and it does not key the radio.
- Themes are System, Deep (`data-theme="deep"`), Night, and Daylight. Do not invent a fifth theme in this repository.
- ADIF import and export keep every field, including application-defined and user-defined fields, and dual-write POTA `SIG` / `SIG_INFO` with `POTA_REF` / `MY_POTA_REF`.
- Clean-room MIT. Implement from published specifications. Do not copy or translate GPL or LGPL source. New dependencies must stay inside [deny.toml](deny.toml): MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, or Unicode-DFS-2016.
- Callsigns in code, tests, docs, and fixtures come from the fictional set in [CONTRIBUTING.md](CONTRIBUTING.md). The example grid is `FN31`.
- Comments use generic public-release wording. They describe what the code does.

## Verification

CI runs on a push to `main` only. It does not run on a pull request. Before opening a pull request, run:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

The desktop shell, when it exists, is built with `cargo tauri`, not `cargo test --workspace`.

## GitHub-first workflow

All human contributors and AI agents must follow this workflow.

1. Before starting work, find or open a GitHub Issue in the relevant `fathomradio/*` repository. Track all work there, including bugs, feature requests, roadmap items, and handoffs between contributors or agents. Cross-link related issues when work spans repositories.
2. Link every pull request to its tracking issue in the PR description. Use `Refs #N` for partial work or `Closes #N` when merging the PR completes the issue.
3. Update the issue thread as work changes and before each handoff. Include current status, decisions and their rationale, blockers, and concrete next steps. Link relevant PRs and verification results so someone else can resume without private chat history.

Record active TODOs, architecture decisions, and handoff state in the issue or PR. Never leave them only in a local file or private chat. If details live in a PR, summarize them and link the PR from the issue.
