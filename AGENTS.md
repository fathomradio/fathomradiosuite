# Instructions for coding assistants

This repository is `fathomradio/fathom`, the shared foundation of the MIT-licensed Fathom Ham Radio Suite. Follow [CONTRIBUTING.md](CONTRIBUTING.md) for workflow, commit and pull request text, licensing, station rules, the shared UI, and the local test commands.

## Suite boundaries

- `fathomradio/fathom` — shared Rust crates, the shared UI, theme, and waterfall, `fathom-ipc`, `fathom-stationd`, and the canonical suite docs.
- `fathomradio/fathomcw` — CW only. Do not add a Morse decoder, encoder, or CW catalog here.
- `fathomradio/fathommodem` — the lean HF data modem and TNC transport. Raw TCP `8300` command, `8301` data, `8302` KISS, `8303` native JSON. Do not grow operator chat or a waterfall product UI here.
- `fathomradio/fathomdigital` — human-facing digital QSO and messaging modes.
- `fathomradio/fathomlogger` — SQLite WAL and FTS5 system of record. Do not add a log database here. The shared ADIF codec lives in `fathom-adif`.

## Clean room

Implement from published specifications. [deny.toml](deny.toml) is the license allow list (MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, Unicode-DFS-2016). `cargo deny check` must pass. No copyleft Rust crates. Hamlib stays dynamically loaded or a separate `rigctld`. Do not vendor it.

## Safety and the Pi 5

- Listeners and CAT clients bind loopback. Managed `rigctld` listens on `127.0.0.1` only, and only when `manage_rigctld` is set. The default is off.
- One process owns PTT. The key guard, the watchdog, and `install_tx_release` (panic hook plus SIGINT and SIGTERM) let the transmitter go.
- A passive receive path never sends PTT and never sends the rigctl `t` command. New rig clients start passive.
- If the radio cannot be opened, return the standalone link. Receiving continues.
- `fathom-pskreporter` is strictly off by default.
- The audio callback only pushes or pops `SpscRing`.
- Keep DSP costs suitable for a Raspberry Pi 5.

## Shared UI

React 19, Vite 8, Tailwind CSS v4, IBM Plex Sans and IBM Plex Mono, Radix, Lucide. Themes are System, Deep (`data-theme="deep"`), Night, and Daylight. The WebGL2 waterfall in `@fathom/waterfall` is the baseline. WebGPU is optional and shares the WebGL2 history layout. Promote a visual or DSP improvement into this repository instead of forking a token, a shader uniform, or a control.

## Style

Comments say what the code does. Operator-facing text stays generic: no product comparisons, no review-note history, no chat links, and no `Co-authored-by` trailers. Fixtures use `N0CALL`, `K1ABC`, `K1AMXT`, `W1AMXY`, and grid `FN31`.

## Verification

GitHub Actions CI runs on a push to `main`, and on `workflow_dispatch`. It does not run on a pull request. Before opening a pull request, run:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
npm ci
npm run typecheck
npm run build
```

Paste the results in the pull request.

## GitHub-first workflow

All human contributors and AI agents must follow this workflow.

1. Before starting work, find or open a GitHub Issue in the relevant `fathomradio/*` repository. Track all work there, including bugs, feature requests, roadmap items, and handoffs between contributors or agents. Cross-link related issues when work spans repositories.
2. Link every pull request to its tracking issue in the PR description. Use `Refs #N` for partial work or `Closes #N` when merging the PR completes the issue.
3. Update the issue thread as work changes and before each handoff. Include current status, decisions and their rationale, blockers, and concrete next steps. Link relevant PRs and verification results so someone else can resume without private chat history.

Record active TODOs, architecture decisions, and handoff state in the issue or PR. Never leave them only in a local file or private chat. If details live in a PR, summarize them and link the PR from the issue.
