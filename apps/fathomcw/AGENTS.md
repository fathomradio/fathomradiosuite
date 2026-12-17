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
