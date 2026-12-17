# Instructions for coding assistants

FathomLogger is the local-first ham radio logbook in the MIT-licensed Fathom Ham Radio Suite, next to FathomCW (`fathomradio/fathomcw`), FathomDigital (`fathomradio/fathomdigital`), and FathomModem (`fathomradio/fathommodem`).

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for workflow, commit and pull request text, licensing, privacy, and test commands. Read these before changing behavior:

- [docs/architecture.md](docs/architecture.md) — crate graph, SQLite model, sync queue, contest and award engines, spot aggregator, suite IPC.
- [docs/shared-ui-spec.md](docs/shared-ui-spec.md) — theming, windowing, and keyboard-first logging. The desktop shell is specified here and is not in the tree yet.
- [docs/roadmap.md](docs/roadmap.md) — what is scaffolded and what comes next.

## Product rules

- The log is the operator's. SQLite on disk is the source of truth. Network sync, spot sources, and callsign lookup stay off until the operator turns that target on.
- Listeners and the suite bus bind to `127.0.0.1` unless the operator chooses another address.
- One process owns the radio's COM port. The others follow rig state on the suite bus.
- ADIF import and export keep every field, including application-defined and user-defined fields.
- New dependencies must stay inside [deny.toml](deny.toml): MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, or Unicode-DFS-2016. No GPL or LGPL crates.
- Callsigns in code, tests, docs, and fixtures come from the fictional set in [CONTRIBUTING.md](CONTRIBUTING.md). The example grid is `FN31`.

## Verification

```bash
cargo fmt --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

The desktop shell, when it exists, is built with `cargo tauri`, not `cargo test --workspace`.
