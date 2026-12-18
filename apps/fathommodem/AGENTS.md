# Instructions for coding assistants

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for every change: workflow, commit and pull request text, public-release style, product rules, the suite boundaries, and the local test commands. The rules below are the boundaries an agent must not cross.

## Suite

FathomModem is the lean HF data modem and TNC transport. The other fathomradio repositories are hard boundaries:

- `fathomradio/fathom` — shared foundation (shared Rust crates, shared UI/theme/waterfall kit, `fathom-stationd`, canonical suite docs). Promote a cross-suite improvement into this repository.
- `fathomradio/fathommodem` — this repository: `fathommodem-dsp`, `fathommodem-fec`, `fathommodem-phy`, `fathommodem-link`, `fathommodem-broadcast`, `fathommodem-hostif`, `fathommodem-sim`, `fathommodem-rt`, `fathommodem-audio`, `fathommodem-rig`, and the CLI. Raw TCP `8300` command, `8301` data, `8302` KISS, `8303` native JSON.
- `fathomradio/fathomcw` — CW only (skimmer/decoder, telnet spot server).
- `fathomradio/fathomdigital` — human-facing digital QSO and messaging modes. Operator keyboard chat, HF email UIs, and the full waterfall UX stay there.
- `fathomradio/fathomlogger` — system of record (SQLite WAL and FTS5, lossless ADIF 3.1.x, awards, spot aggregator, sync queue).

## Clean room

Implement from published specifications and papers, and from the open on-air format version 3 in [docs/on-air-format.md](docs/on-air-format.md). Never copy GPL, LGPL, proprietary, or other projects' source, including a translation of it. No copyleft Rust crates. [deny.toml](deny.toml) is the license allow list. `cargo deny check` must pass. Hamlib stays dynamic or a separate rigctld. Do not vendor it.

## Safety and naming

Describe keyboard-to-keyboard chat and HF email clients in those words. `KISS` and `TCP` are fine. The host interface binds to `127.0.0.1` by default. Preserve the PTT watchdog, the key guard, and the release on panic and on signal. A passive receive path never sends PTT and never sends the rigctl `t` command. Tests never key a radio.

## Verification

GitHub Actions CI runs only on a push to `main`. A pull request does not run it. Before you open a pull request, run:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

Also run `scripts/check-example-calls.sh`. Paste the results in the pull request.

## GitHub-first workflow

All human contributors and AI agents must follow this workflow.

1. Before starting work, find or open a GitHub Issue in the relevant `fathomradio/*` repository. Track all work there, including bugs, feature requests, roadmap items, and handoffs between contributors or agents. Cross-link related issues when work spans repositories.
2. Link every pull request to its tracking issue in the PR description. Use `Refs #N` for partial work or `Closes #N` when merging the PR completes the issue.
3. Update the issue thread as work changes and before each handoff. Include current status, decisions and their rationale, blockers, and concrete next steps. Link relevant PRs and verification results so someone else can resume without private chat history.

Record active TODOs, architecture decisions, and handoff state in the issue or PR. Never leave them only in a local file or private chat. If details live in a PR, summarize them and link the PR from the issue.
