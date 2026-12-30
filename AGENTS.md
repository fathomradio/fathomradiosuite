# Fathom

Start with the [tracking issue](CONTRIBUTING.md#workflow). Follow the [rules for outside code](CONTRIBUTING.md#outside-code) and use [fictional calls](CONTRIBUTING.md#callsigns-and-grids-in-the-tree).

Shared Rust crates live in `crates/` and UI packages in `packages/`. For contract changes, check the [station API](docs/station-api.md) and [compatibility guide](docs/compatibility.md). Identify affected apps and link their pin updates.

Start rig clients passive. Keep listeners on loopback and managed `rigctld` opt-in. Passive receive never sends PTT or rigctl `t`. Preserve one PTT owner, the key guard, watchdog and `install_tx_release`. Keep callbacks limited to `SpscRing`. Test with fake radios.

Run the [local checks](CONTRIBUTING.md#local-verification) before opening a PR.
