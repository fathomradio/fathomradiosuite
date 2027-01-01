# Contributing to FathomLogger

FathomLogger owns the suite logbook. The Rust workspace contains the engine and CLI. The [web package](web/index.tsx) builds the theme picker for the [planned desktop shell](docs/shared-ui-spec.md).

## Workflow

1. Find or open a tracking issue before starting. Link related issues across repositories.
2. Branch from `main` and keep the PR focused on one topic. Never push directly to `main`, force-push or rewrite history. For a bug, reproduce it and add a regression test where practical. Run focused tests as you work.
3. Review the diff and run the [local checks](#local-verification). Open a pull request against `main` with `Closes #N` for completed work or `Refs #N` for partial work. Leave merging to the maintainer.
4. Explain what changed and why. Include commands, results, OS, hardware and untested areas in the PR. Keep the issue current through handoff. Link the PR and summarize results, decisions, reasons, blockers and remaining work so others can resume without chat history.

Format with `cargo fmt --all`. Name changes to ADIF, the SQLite schema, contest scoring, sync or the suite bus in the PR title.

## Suite

Keep the SQLite log (WAL and FTS5) behind `spawn_logbook`. This repository also owns lossless ADIF 3.1.x, awards, the spot aggregator, sync queue, WSJT-X UDP codec and real-time worked-before and needed index. Dual-write POTA as `SIG` / `SIG_INFO` and `POTA_REF` / `MY_POTA_REF`. Dual-write SOTA the same way with `SOTA_REF` / `MY_SOTA_REF`.

Keep DSP, modems and decoders in their [operating apps](https://github.com/fathomradio/fathom#suite). Reuse the shared crates, UI, waterfall and `fathom-stationd` from `fathom`.

## Commits and pull request text

Use plain language in commits and PRs. Omit trailers (including `Co-authored-by`), generated footers and chat links.

## Public-release style

- Comments and docs describe what the code does, in generic public-release wording. No internal notes, review-report codes, station nicknames, or "this used to..." history.
- Do not put real callsigns, names, addresses, or station locations in the repository. Use the fictional set below. The example grid is `FN31`.

### Fictional callsigns

`N0CALL`, `K1ABC`, `K1AMXT`, `W1AMXY`.

A new example, whatever its prefix, needs a four-letter suffix (for example `K1AMXR` or `DL1AMXT`). One- and two-letter suffixes are reserved for a call-shape test that says it is a shape test.

## Outside code

FathomLogger is GPL-2.0-or-later. Contributions are accepted under GPL-2.0-or-later.

Write the logbook, ADIF, Cabrillo, award math, and the WSJT-X UDP codec from published specifications where they exist. You may also reuse, port or translate code from another project when its license lets us offer it under GPL-2.0-or-later: MIT, BSD, ISC, Zlib, Boost, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

- Read the license in the file itself, since one project can hold several.
- Keep its copyright lines and license notice in the file. Name the project, version and license there, and add it to [NOTICE.md](NOTICE.md).
- Say in the pull request what was taken and from where.
- Code under Apache-2.0 alone, or under version 3 of the GPL, alone or "or later", needs the maintainer's decision before it is copied. It would put the source of that app under version 3. A library under Apache-2.0 is fine as a dependency.
- Never use proprietary or leaked source, code without a license, or code under GPL-2.0-only.

Third-party dependencies must pass `cargo deny check`. [deny.toml](deny.toml) is the allow list: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, Unicode-DFS-2016, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later. Run it when you add or upgrade a crate, and again before you open a pull request.

## Shared UI

FathomLogger, FathomCW, FathomDigital, and FathomModem share one visual language, documented in [docs/shared-ui-spec.md](docs/shared-ui-spec.md). The themes are System, Deep (`data-theme="deep"`), Night, and Daylight. System is the default. The logger dev server is `127.0.0.1:43120`.

When a better pattern shows up in any of the four — a token, a control, a keyboard shortcut, a window behavior — all four adopt it. Update the spec in the same change as the logger, and call out the follow-up for the other apps in the pull request. Do not fork a logger-only theme.

## Station, safety, and Raspberry Pi 5

The station computer includes a Raspberry Pi 5. The logger has to run there on its own.

- **Loopback only.** Listeners, the dev server, and the suite bus bind to `127.0.0.1`. They do not bind a LAN address or `0.0.0.0`. There are two exceptions. Sharing the club log over a network, which the operator turns on, opens one private address over TLS (see [field-sync.md](docs/field-sync.md#share-over-a-private-network)). It has no request for a radio, a file or a setting, and nothing else may listen there. The map as video opens one private address without TLS, because TVs take no certificate that this computer makes. The operator turns it on and chooses the network. It gives the picture to those who know its secret address, and takes no command.
- **Standalone fallback.** Logging, search, and ADIF import and export work when `fathom-stationd` and the other suite apps are absent. A missing peer is a quiet status, not a failed start.
- **One owner of the rig and PTT.** One process on the machine owns the radio. FathomLogger displays frequency and mode from that owner and sends QSY as a request. It does not open a COM port another Fathom process already owns, and it does not key the radio.
- **Public wording.** Operator-facing text, comments, and docs stay generic. No real station identity in the tree.

## Product rules

- **Privacy.** LoTW, QRZ Logbook, ClubLog, eQSL, spot sources, and callsign lookup are off until the operator enables that target. No telemetry.
- **Radio.** Serial line settings follow the radio's driver defaults unless the operator set them.
- **Log.** SQLite on disk is the source of truth. `spawn_logbook` owns the connection. Import and export keep every ADIF field, including application-defined and user-defined fields.

## Shared foundation

Cargo needs read access to the private `fathomradio/fathom` repository. If Git already has credentials, set `CARGO_NET_GIT_FETCH_WITH_CLI=true` to use them. CI uses `FATHOM_READ_TOKEN` for its checkout.

The shared crates come from `fathomradio/fathom` at one reviewed commit. `[workspace.dependencies]` in [Cargo.toml](Cargo.toml) pins it with `rev = "…"`, and CI checks out the same commit. When you move the pin, change every foundation `rev` in `Cargo.toml` and the `ref` in [.github/workflows/ci.yml](.github/workflows/ci.yml) together, and record the commit in the tracking issue and [compatibility guide](https://github.com/fathomradio/fathom/blob/main/docs/compatibility.md#current-pin).

Run `npm run foundation` at the repository root before `npm ci`. It checks the root `.foundation/` checkout against the Cargo pin. If Git needs a separate authenticated clone on first setup, run these commands from the repository root with `REV` set to that pin.

```bash
git clone --no-checkout https://github.com/fathomradio/fathom.git .foundation
git -C .foundation checkout --detach "$REV"
```

For an existing checkout, inspect local edits before switching revisions. Rerun the foundation step to verify the pin.

To build against a local checkout of `fathomradio/fathom`, override the pin on the command line and leave `Cargo.toml` unchanged:

```bash
cargo test --workspace --config 'patch."https://github.com/fathomradio/fathom".fathom-ipc.path="../fathom/crates/fathom-ipc"'
```

Add one `--config` per crate you are changing. A local override is for development only. A pull request moves the pin to a commit on `fathomradio/fathom` and never commits a `[patch]` section.

## Local verification

[CI](.github/workflows/ci.yml) runs on pushes to `main` and manual dispatch. Check the UI from the repository root with Node 24 and [foundation access](#shared-foundation).

```bash
npm run foundation
npm ci
npm run typecheck
npm run lint
npm test
npm run build
```

Use [Rust 1.97.0](rust-toolchain.toml) and a C and C++ compiler, for the bundled SQLite and video encoder. The tests need no external services. Install cargo-deny separately with `cargo +stable install cargo-deny --locked` if needed. Run the following with the project toolchain.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

The desktop shell has its own workspace on the stable toolchain. Linux needs the WebKitGTK 4.1, ALSA and OpenSSL development packages: `sudo apt-get install libwebkit2gtk-4.1-dev libasound2-dev libssl-dev`.

```bash
cd src-tauri
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check
```

The shell's [deny.toml](src-tauri/deny.toml) has the same allow list, with one exception for a crate that Tauri brings in.

The `fathomlogger` binary checks ADIF, writes Cabrillo, and validates a QSO:

```bash
cargo run -p fathomlogger-cli -- version
cargo run -p fathomlogger-cli -- help
```

## Testing

- **ADIF.** A round trip must keep application-defined and user-defined fields, and the original text of a field whose value did not change. POTA stays lossless in both `SIG` / `SIG_INFO` and `POTA_REF` / `MY_POTA_REF`. SOTA does the same with `SOTA_REF` / `MY_SOTA_REF`.
- **Storage.** New schema changes get a new migration. The WAL test must still see `journal_mode=wal`.
- **Scoring.** Contest dupes and award credits need a fixture QSO, not a hand-waved total.
- **Sync.** Queue tests drive a fake clock. Do not sleep on wall time.
- **Calls.** Fixtures use the fictional set above.
