# FathomCW

Start with the [tracking issue](CONTRIBUTING.md#workflow). Follow the [clean-room rules](CONTRIBUTING.md#clean-room-license) and [callsign list](scripts/example-calls.txt). Format only changed Rust files.

Keep CW decoding in `crates/fathom-core`. The skimmer never requests PTT. Preserve offline reception. For CAT changes, distinguish the [two fathom-rig crates](CONTRIBUTING.md#shared-foundation) before editing.

Rebuild WASM after decoder changes. Workspace tests exclude `src-tauri/`. Run the [required checks and applicable desktop, web or decoder tests](CONTRIBUTING.md#testing) before opening a PR.
