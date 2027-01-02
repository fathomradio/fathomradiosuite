# Contributing to the Fathom Radio suite

Each app has its own guide beside it, such as [FathomLogger's](apps/fathomlogger/CONTRIBUTING.md). This one is for the whole suite and for the shared code: the Rust crates, UI packages, station daemon and documentation for the GPL-licensed Fathom Ham Radio Suite.

## Workflow

1. Find or open a tracking issue before starting.
2. Branch from `main` and keep the PR focused on one topic. Add or update tests for changed behavior. Run focused tests as you work.
3. Review the diff and run the [local checks](#local-verification). Open a pull request against `main` with `Closes #N` for completed work or `Refs #N` for partial work. Leave merging to the maintainer.
4. Explain what changed and why. Include commands, results, OS, hardware and untested areas in the PR. Keep the issue current through handoff. Link the PR and summarize results, decisions, reasons, blockers and remaining work so others can resume without chat history.

## Boundaries

Check [which app owns what](README.md#the-apps) before moving code. Keep changes in the owning crate or package. Promote patterns shared by multiple apps here, including reusable UI, DSP and [brand assets](brand/README.md). Keep modes, operator chat, transport and the log database in their respective apps. The shared ADIF codec belongs in `fathom-adif`.

## Outside code

The license is GPL-2.0-or-later, `Copyright (C) 2026 FathomRadio contributors`. Contributions are accepted under GPL-2.0-or-later.

Implement from published specifications, standards, and papers where they exist. You may also reuse, port or translate code from another project when its license lets us offer it under GPL-2.0-or-later: MIT, BSD, ISC, Zlib, Boost, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

- Read the license in the file itself, since one project can hold several.
- Keep its copyright lines and license notice in the file. Name the project, version and license there, and add it to [NOTICE.md](NOTICE.md).
- Say in the pull request what was taken and from where.
- Code under Apache-2.0 alone, or under version 3 of the GPL, alone or "or later", needs the maintainer's decision before it is copied. It would put the source of that app under version 3. A library under Apache-2.0 is fine as a dependency.
- Never use proprietary or leaked source, code without a license, or code under GPL-2.0-only.

Third-party dependencies must pass `cargo deny check`. [deny.toml](deny.toml) is the allow list: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, Unicode-DFS-2016, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later. Hamlib is LGPL-2.1-or-later. Load it at runtime or talk to a separate `rigctld`, so that operators can replace it.

## Station and safety

- Bind listeners and CAT clients to loopback. `127.0.0.1` is the address the managed daemon uses. Listeners have one exception, `fathom-gateway`, within the rules in [docs/gateway-design.md](docs/gateway-design.md). CAT clients have one as well: an Icom radio that the operator names with `--network`, at an IPv4 address of a private network, receive only.
- One process owns the rig and PTT. `fathom-stationd` is that process. An app that cannot reach it opens a standalone link and keeps receiving. An app that keys while the station is up asks for the PTT lease.
- Arm a PTT watchdog on every key. Hold the key in the RAII guard. Install the panic and signal release at startup so a fault or SIGINT or SIGTERM lets the transmitter go.
- Passive receive reads frequency and mode. It does not send PTT. It does not send the rigctl `t` command.
- Managed `rigctld` stays off unless the operator turns it on. When the daemon or the library is absent, open the standalone link and keep receiving.
- `fathom-pskreporter` stays off until the operator configures it. The suite sends no telemetry of its own.
- The audio callback pushes or pops `SpscRing` only. It takes no locks, allocates nothing, and decodes nothing.
- DSP stays suitable for a Raspberry Pi 5. A heavier DSP change should say what it costs.
- Tests key a fake radio on a loopback port. They do not key hardware.

## Shared UI

Follow the [interface guide](docs/interface.md) for names, places, shortcuts, colors and command line help.

React 19, Vite 8, Tailwind CSS v4, IBM Plex Sans (400, 500, 600) and IBM Plex Mono (400, 500), Radix primitives, Lucide.

Themes, on `data-theme`:

| Theme | Attribute | Role |
| --- | --- | --- |
| System | `system` | Follows the OS light or dark setting and the OS accent. This is the selection apps apply at startup. |
| Deep | `deep` | The built-in dark tokens. They are also the `@theme` defaults. |
| Night | `night` | Red and dim, for a dark shack. |
| Daylight | `daylight` | High contrast for a bright room. |

Tokens: `--color-abyss`, `--color-panel`, `--color-line`, `--color-ink`, `--color-muted`, `--color-amber`, `--color-foam`. The page grid and the gap inside a control are 8 px. `:focus-visible` is a 2 px amber outline with a 1 px offset.

The waterfall history is one 8-bit texel per bin, a per-row dB range, and a 256-color palette. WebGL2 is the baseline. WebGPU is optional and uses that same layout. Palettes are the shared stops (`ocean`, `vivid`, `heat`, `gray`, `red`), storage key `fathom.palettes`.

## Callsigns and grids in the tree

Fixtures, tests, and docs use the fictional set: `N0CALL`, `K1ABC`, `K1AMXT`, `W1AMXY`, and grid `FN31`. The tree does not carry a real callsign, name, or location. `cty.dat` and `Master.scp` are loaded from files the operator supplies. The fixtures in this repository are short samples written here, not a country file and not a check-partial master.

`N0CALL` is accepted by the callsign parser. The spot uploader refuses it as the operator's own station, because that placeholder must not be published.

## Style of comments and texts

Comments and operator-facing text say what the code does. They use the suite's own names. They do not name other applications, do not compare products, and do not keep review notes. Commit messages follow the same rule. Do not add a `Co-authored-by` trailer.

## Local verification

`scripts/check.sh PART` runs what CI runs, and `scripts/check.sh` without a part lists them. A part is `shared`, one of the apps, `website`, `deny`, `tree` or `suite`. `scripts/affected.mjs` names the parts that your branch affects.

CI runs the same checks for the affected parts only. A change to shared code checks the apps that use it. The commands below are those of the shared code.

[CI](.github/workflows/ci.yml) runs on pull requests and on pushes to `main`, for the parts that changed. Run both groups locally before opening a PR.

Use stable Rust and the platform sound headers for `cpal` (`pkg-config` and `libasound2-dev` on Debian or Ubuntu). The `soapy` line also needs `libsoapysdr-dev`. Tests need loopback sockets. Installing `rigctld` enables the Hamlib dummy radio test. To match CI, install cargo-deny with `cargo install cargo-deny --version 0.22.3 --locked`.

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo clippy -p fathom-audio --features alsa-direct,input-gain --all-targets -- -D warnings
cargo test -p fathom-audio --features alsa-direct,input-gain
cargo clippy -p fathom-rig --all-targets -- -D warnings
cargo test -p fathom-rig
cargo clippy -p fathom-receivers --all-targets --features soapy -- -D warnings
cargo deny check
```

For changes to station contracts, see the [cross-app check](docs/compatibility.md#suite-check) with a fake radio.

Use Node 24 as in CI. Run the UI checks from the repository root.

```bash
npm ci
npm run typecheck
npm run build
npm run test -w @fathom/waterfall
npm run test -w @fathom/map
npm run test -w @fathom/ui
node --test scripts/*.test.mjs
```
