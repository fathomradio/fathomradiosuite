<h1><img src="brand/wordmark.svg" alt="FathomLogger" height="56"></h1>

FathomLogger is the local-first ham radio logbook and shack command center in the [Fathom Ham Radio Suite](https://github.com/fathomradio/fathom). The log lives in a SQLite file on the machine. Search, dupe checking, award progress, and contest scoring run without a network. LoTW, QRZ Logbook, ClubLog, eQSL, POTA, spot feeds, and callsign lookup are designed as optional sync targets that stay off until the operator turns one on.

The shared foundation is [fathomradio/fathom](https://github.com/fathomradio/fathom): shared Rust crates, the shared UI, theme, and waterfall kit, `fathom-stationd`, and the canonical suite docs. The operating apps are [FathomCW](https://github.com/fathomradio/fathomcw) (multi-channel CW skimmer), [FathomDigital](https://github.com/fathomradio/fathomdigital) (digital modes), and [FathomModem](https://github.com/fathomradio/fathommodem) (HF data modem). This repository is [fathomradio/fathomlogger](https://github.com/fathomradio/fathomlogger). It does not host DSP, modems, or decoders. The four apps share one visual language, documented in [docs/shared-ui-spec.md](docs/shared-ui-spec.md), and one local bus so they can follow the same radio without opening its COM port twice.

This repository is the engine and the contract for that logger. The desktop window is specified and not built yet. See [docs/roadmap.md](docs/roadmap.md).

- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [Exchange and verify field contacts](docs/field-sync.md)
- [Shared UI](docs/shared-ui-spec.md)
- [Contributing](CONTRIBUTING.md)

## What the engine does

- Stores QSOs in SQLite with WAL, FTS5 search, and ordered schema migrations.
- Parses and writes ADIF 3.1.x, keeping application-defined and user-defined fields and the original text of a field that was not edited.
- Writes Cabrillo 3.0 for a contest export.
- Scores a contest in memory (dupe by call, band, and mode; multipliers by DXCC entity, state, or grid).
- Tracks DXCC, WAS, VUCC, WAZ, IOTA, and POTA activator and hunter credits.
- Classifies POTA (activator, hunter, park-to-park, two-fer / N-fer) and SOTA (activator, chaser, summit-to-summit).
- Merges spots from a telnet cluster, the RBN, POTA, SOTA, and PSK Reporter, marks needed entities, and builds a one-click QSY.
- Queues sync work with backoff, a lease so a dead worker is retried, and a conflict hold that does not retry itself.
- Shares rig state on a local bus and decodes WSJT-X UDP schema 2 and 3, including Logged ADIF.

## Local FathomCW spots

Start FathomCW with its default loopback logger feed. From this checkout run
`cargo run -p fathomlogger-cli -- telnet K1AMXT`, replacing the example with your
callsign. This client supports the passwordless FathomCW feed on 127.0.0.1 port
7300 only. Leave authentication enabled on any shared feed.

A spot shows the station, frequency in Hz, CW mode, UTC time and copy count.
Clicks on calls in CW print draft details. The client never keys or tunes a
radio and never modifies a saved log. Stop with Ctrl+C. Restart to reconnect.
Recent spots can replay at login. The feed supplies time to the nearest minute,
so the client fills seconds with zero and infers the nearest UTC date.

For a disposable check run `cargo run -p fathomlogger-cli -- telnet K1AMXT --practice`
and click a call in CW. The first valid click writes and verifies one contact
in memory, then exits and discards the log. Practice times out after 60 seconds
of inactivity. Use the local_cluster example from FathomCW to try this without
a receiver.

## Layout

```
crates/fathomlogger-core     QSOs, stations, contest entry, the logbook thread
crates/fathomlogger-adif     ADIF 3.1.x and Cabrillo
crates/fathomlogger-db       SQLite WAL, FTS5, parks, summits, sync rows
crates/fathomlogger-awards   DXCC, WAS, VUCC, WAZ, IOTA, POTA
crates/fathomlogger-spots    de-duplication, needed entities, QSY
crates/fathomlogger-sync     offline queue, retry, conflicts
crates/fathomlogger-ipc      suite bus and the WSJT-X UDP codec
crates/fathomlogger-cli      check-adif, cabrillo, validate
docs/                        architecture, roadmap, shared UI contract
```

The crate graph is in [docs/architecture.md](docs/architecture.md).

## Building

Rust 1.89, pinned in [rust-toolchain.toml](rust-toolchain.toml). A C compiler is required because SQLite is built with the crate. No system SQLite package is required.

The shared crates require Git read access to `fathomradio/fathom`. Use `CARGO_NET_GIT_FETCH_WITH_CLI=true` with your configured Git credentials. To try local crates, use a Cargo patch in your untracked local configuration. Keep the committed revision unchanged.

Run `cargo run -p fathomlogger-cli -- station` to check station availability. The logger can work standalone when the station daemon is unavailable.

For the shared theme picker, use Node 24 and run `npm run foundation`, `npm ci`, `npm run typecheck` and `npm run build`. The setup script checks that the local `.foundation` checkout matches the Rust revision. Update the CI checkout ref with the Cargo pins.

CI checks the UI, formatting, Clippy and tests on a push to `main`. Run the same commands locally before a pull request, plus the license gate:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

Release builds use thin LTO and one codegen unit, matching FathomCW. Tests are optimized at `opt-level = 2`.

```bash
cargo run -p fathomlogger-cli -- version
cargo run -p fathomlogger-cli -- validate --call N0CALL --date 20261217 --time 194400 --band 20M --mode CW --freq 14.025
cargo run -p fathomlogger-cli -- check-adif log.adi
cargo run -p fathomlogger-cli -- cabrillo log.adi --call N0CALL --contest TEST --operator SINGLE-OP --band ALL --power LOW
```

`cargo deny check` enforces the license list in [deny.toml](deny.toml) when cargo-deny is installed. New dependencies must be MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, or the Unicode data licenses named there.

## License

[MIT](LICENSE). Copyright (c) 2026 FathomRadio contributors.
