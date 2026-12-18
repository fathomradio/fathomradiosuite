# Instructions for coding agents

FathomDigital (`fathomradio/fathomdigital`) is the human-facing digital QSO and messaging application in the Fathom amateur-radio suite. Follow [CONTRIBUTING.md](CONTRIBUTING.md) for workflow, commit text, tests, and the product rules. These rules are not optional:

- **Suite boundaries.** `fathomradio/fathom` is the shared foundation: shared Rust crates, the shared UI, theme, and waterfall kit, `fathom-stationd`, and the canonical suite docs. This repository is weak-signal modes, keyboard modes, SSTV and FreeDV, and the operator chat and HF email UI on FathomModem's raw TCP host interface (`127.0.0.1`: `8300` command, `8301` data, `8302` KISS, `8303` native JSON). `fathomradio/fathomcw` is CW only. `fathomradio/fathommodem` is the lean HF data modem and TNC transport. `fathomradio/fathomlogger` is the QSO and ADIF system of record.
- **No CW here.** This tree does not grow a CW decoder, encoder, catalog row, or Morse table. All CW lives in `fathomradio/fathomcw`.
- **No local log.** This tree does not grow a QSO database or an ADIF system of record. When `fathom-stationd` or `fathomlogger` is down, decoding and the operator UI stay up.
- **Clean-room MIT.** Implement modes from published specifications, papers, and standards. Never copy, translate, or port GPL, LGPL, or proprietary code. WSJT-X, JS8Call, fldigi, and QSSTV are GPL. Proprietary modems (VARA, PACTOR, CLOVER, G-TOR) are closed and stay external TNC bridges. A dependency whose license is outside `deny.toml` does not land. Hamlib, when it arrives, is linked dynamically or run as `rigctld`, and is never vendored.
- **Shared UI.** Tauri v2, React 19, Vite 8, Tailwind CSS v4, IBM Plex Sans and IBM Plex Mono, Radix, and Lucide. Themes are System, Deep (`data-theme="deep"`), Night, and Daylight. The GPU waterfall baseline is WebGL2, with WebGPU optional. Promote a cross-suite improvement into `fathomradio/fathom`.
- **Station and safety.** Bind `127.0.0.1` only. Arm a PTT watchdog on transmit, and drop PTT if the transmit path stalls. Passive receive never sends PTT. `fathom-pskreporter` is strictly off by default. The app sends no telemetry.
- **Hot path.** The audio callback only pushes or pops a lock-free ring. That thread takes no locks, does no allocation, and does no decoding.
- **Raspberry Pi 5.** DSP stays suitable for a Pi 5. A DSP change reports CPU cost.
- **Local verification.** GitHub Actions CI runs on pushes to `main` only. Before opening a pull request, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo deny check` must pass. A mode that can encode gets a golden WAV under `crates/fathomdigital-modes/tests/vectors/`, generated here.
- **Callsigns in fixtures.** Use `N0CALL` and grid `FN31` only. The tree holds no real callsigns, names, or locations.
- **Public-release style.** Comments say what the code does. Operator-facing text stays generic: no product comparisons, no review-note history, no chat links, and no `Co-authored-by` trailers.

## GitHub-first workflow

All human contributors and AI agents must follow this workflow.

1. Before starting work, find or open a GitHub Issue in the relevant `fathomradio/*` repository. Track all work there, including bugs, feature requests, roadmap items, and handoffs between contributors or agents. Cross-link related issues when work spans repositories.
2. Link every pull request to its tracking issue in the PR description. Use `Refs #N` for partial work or `Closes #N` when merging the PR completes the issue.
3. Update the issue thread as work changes and before each handoff. Include current status, decisions and their rationale, blockers, and concrete next steps. Link relevant PRs and verification results so someone else can resume without private chat history.

Record active TODOs, architecture decisions, and handoff state in the issue or PR. Never leave them only in a local file or private chat. If details live in a PR, summarize them and link the PR from the issue.
