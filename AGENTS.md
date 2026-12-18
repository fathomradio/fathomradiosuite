# Fathom

Shared Rust crates live in `crates/` and reusable UI in `packages/`. Check [station API](docs/station-api.md) and [compatibility](docs/compatibility.md) before changing a contract. Identify affected consumers and link their pin updates.

Start rig clients passive. Keep managed `rigctld` opt-in and loopback only. Preserve single-owner PTT, the key guard, watchdog and `install_tx_release`. Passive RX never sends PTT or rigctl `t`. Keep audio callbacks ring-only.

Follow [the workflow](CONTRIBUTING.md#workflow) starting with the tracking issue. Follow the repository’s licensing and fixture rules. Use the closest existing test to check the change, then run the [pre-PR checks](CONTRIBUTING.md#local-verification). Report what changed, what passed and what remains unverified.
