# Contributing to FathomLogger

FathomLogger is the local-first logger in the Fathom Ham Radio Suite. The Rust workspace is the logbook engine. The desktop shell will be the same Tauri, React, and Tailwind stack as FathomCW, under the contract in [docs/shared-ui-spec.md](docs/shared-ui-spec.md).

The maintainer reviews and merges every change. These rules apply to every pull request, whether you write it yourself or with a coding assistant.

## Workflow

- Work on a branch and open a pull request. Never push to `main`, force-push, or rewrite history.
- One topic per pull request. Keep it small enough to review, and split unrelated fixes.
- This repository is rustfmt-clean. Run `cargo fmt --check` before opening a pull request. Format only the files you change when you are editing an older commit that predates a rustfmt change.
- A change to ADIF, the SQLite schema, contest scoring, sync, or the suite bus should say so in the pull request title.

## Commits and pull request text

- Plain, production tone: what changed and why.
- No `Co-authored-by` or other trailers, no "Generated with" footers, and no links to chat sessions, in commits or pull request descriptions.
- The pull request description says what changed, why, how it was tested (commands and results), what OS it ran on, and what was not tested.

## Public-release style

- Comments describe what the code does. No internal notes, review-report codes, or "this used to..." history.
- Do not put real callsigns, names, addresses, or station locations in the repository. Use the fictional set below. The example grid is `FN31`.

### Fictional callsigns

`N0CALL`, `K1ABC`, `K1AMXT`, `W1AMXY`.

A new example, whatever its prefix, needs a four-letter suffix (for example `K1AMXR` or `DL1AMXT`). One- and two-letter suffixes are reserved for a call-shape test that says it is a shape test.

## Suite-wide UI rule

FathomLogger, FathomCW, FathomDigital, and FathomModem share one visual language, documented in [docs/shared-ui-spec.md](docs/shared-ui-spec.md). When a better pattern shows up in any of the four — a token, a control, a keyboard shortcut, a window behavior — all four adopt it. Update the spec in the same change as the logger, and call out the follow-up for the other apps in the pull request.

## Product rules

- **Privacy.** LoTW, QRZ Logbook, ClubLog, eQSL, POTA uploads, spot sources, and callsign lookup are off until the operator enables that target. No telemetry.
- **Network.** The suite bus and any helper socket bind to `127.0.0.1` by default. Reaching the LAN is an explicit choice.
- **Radio.** One suite app owns the COM port. FathomLogger consumes rig state from the bus and sends QSY requests; it does not open a port another Fathom app already owns. Serial line settings follow the radio's driver defaults unless the operator set them.
- **License.** FathomLogger is MIT. New dependencies must be listed in [deny.toml](deny.toml). That list is MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, and the Unicode data licenses named there. No GPL or LGPL dependencies. Run `cargo deny check` when cargo-deny is installed.

## Building

Rust 1.83 or newer, as pinned in [rust-toolchain.toml](rust-toolchain.toml). The SQLite crate builds its own library, so a C compiler is required. No system SQLite and no network services are required to test.

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

The `fathomlogger` binary checks ADIF, writes Cabrillo, and validates a QSO:

```bash
cargo run -p fathomlogger-cli -- version
cargo run -p fathomlogger-cli -- help
```

## Testing

CI may not be running. Run the three commands above locally and paste the results in the pull request.

- **ADIF.** A round trip must keep application-defined and user-defined fields, and the original text of a field whose value did not change.
- **Storage.** New schema changes get a new migration. The WAL test must still see `journal_mode=wal`.
- **Scoring.** Contest dupes and award credits need a fixture QSO, not a hand-waved total.
- **Sync.** Queue tests drive a fake clock. Do not sleep on wall time.
- **Calls.** Fixtures use the fictional set above.
