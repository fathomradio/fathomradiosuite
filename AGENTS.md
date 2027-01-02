# Fathom Radio suite

Start with the [tracking issue](CONTRIBUTING.md#workflow). Follow the [rules for outside code](CONTRIBUTING.md#outside-code) and use [fictional calls](CONTRIBUTING.md#callsigns-and-grids-in-the-tree).

Each app is in `apps/` with an AGENTS.md of its own, and the website is in `website/`. Shared Rust crates live in `crates/` and UI packages in `packages/`. For contract changes, check the [station API](docs/station-api.md) and [compatibility guide](docs/compatibility.md). Change the apps that use it in the same pull request; `scripts/affected.mjs` lists them.

Start rig clients passive. Keep listeners on loopback and managed `rigctld` opt-in. Passive receive never sends PTT or rigctl `t`. Preserve one PTT owner, the key guard, watchdog and `install_tx_release`. Keep callbacks limited to `SpscRing`. Test with fake radios.

Run the [local checks](CONTRIBUTING.md#local-verification) before opening a PR.
