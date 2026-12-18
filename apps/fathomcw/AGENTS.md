# Instructions for coding assistants

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for every change: the suite boundaries, workflow, commit and pull request text, public-release style, clean-room license, shared UI, station and safety rules, and the local test commands.

This repository is `fathomradio/fathomcw`. It is CW only: the multi-channel skimmer and decoder, the local telnet spot server, and the desktop shell. Do not add a non-CW digital mode here. CW stays in this repository and out of `fathomradio/fathomdigital`. Shared Rust crates, the shared UI kit, `fathom-stationd`, and the canonical suite docs belong in `fathomradio/fathom`.

GitHub Actions CI runs on a push to `main` only (manual `workflow_dispatch` is the other way to start it). Before you open a pull request, run these and paste the results:

```bash
cargo test --workspace
cargo clippy
cargo deny check
scripts/check-example-calls.sh
```

## GitHub-first workflow

All human contributors and AI agents must follow this workflow.

1. Before starting work, find or open a GitHub Issue in the relevant `fathomradio/*` repository. Track all work there, including bugs, feature requests, roadmap items, and handoffs between contributors or agents. Cross-link related issues when work spans repositories.
2. Link every pull request to its tracking issue in the PR description. Use `Refs #N` for partial work or `Closes #N` when merging the PR completes the issue.
3. Update the issue thread as work changes and before each handoff. Include current status, decisions and their rationale, blockers, and concrete next steps. Link relevant PRs and verification results so someone else can resume without private chat history.

Record active TODOs, architecture decisions, and handoff state in the issue or PR. Never leave them only in a local file or private chat. If details live in a PR, summarize them and link the PR from the issue.
