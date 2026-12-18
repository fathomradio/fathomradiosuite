# Contributing to FathomDigital

FathomDigital is the human-facing digital QSO and messaging application in the [fathomradio](https://github.com/fathomradio) suite. The maintainer reviews and merges every change. These rules apply to every pull request, whether you write it yourself or with a coding agent.

GitHub Actions runs the Rust checks on a push to `main`, and when a maintainer starts the workflow by hand. A pull request does not run CI. Run the [local verification](#local-verification) commands and paste the results before you open the pull request.

## Suite boundaries

Five repositories. Each one has a hard edge.

| Repository | Owns |
| --- | --- |
| [fathomradio/fathom](https://github.com/fathomradio/fathom) | Shared foundation: shared Rust crates, the shared UI, theme, and waterfall kit, `fathom-stationd`, and the canonical suite docs. |
| [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital) | This repository. Human-facing digital QSO and messaging: weak-signal modes, keyboard modes, SSTV and FreeDV, and the operator chat and HF email UI. |
| [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw) | CW only. Keyboard Morse and the multi-channel skimmer both live there. |
| [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem) | The lean HF data modem and TNC transport. |
| [fathomradio/fathomlogger](https://github.com/fathomradio/fathomlogger) | The system of record for QSOs, including ADIF. |

Chat and HF email in this repository sit on FathomModem's raw TCP host interface. The default station is `127.0.0.1` and four ports: `8300` command, `8301` data, `8302` KISS, `8303` native JSON (one JSON object per line). ARDOP and the open HF data modem stay in FathomModem. This repository owns the session.

**No CW mode here.** All CW lives in `fathomradio/fathomcw`. This tree does not grow a CW decoder, encoder, catalog row, or Morse table.

**No local QSO database or ADIF system of record.** Completed contacts belong in `fathomradio/fathomlogger`. This app still runs when that service is down. It does not grow a second log to fill the gap.

## Workflow

- Work on a branch and open a pull request. Do not push to `main`, force-push, or rewrite history.
- One topic per pull request.
- The workspace is rustfmt-clean. Format with the command in [Local verification](#local-verification). Leave files you did not otherwise change alone.
- Name the pull request for the mode, the audio path, or the UI contract you touched.

## Commits and pull request text

- Plain tone: what changed and why.
- No `Co-authored-by` or other trailers, no "Generated with" footers, and no links to chat sessions.
- The pull request says what changed, why, how it was tested (commands and results), which OS it ran on, and what was not tested. Hardware that was not on the bench is "not tested", not implied.

## Clean-room MIT and `deny.toml`

FathomDigital is MIT. Implement modes strictly from published specifications, papers, and standards. The following are not inputs, not even as a reference while typing:

- Source, headers, and generated tables from GPL or LGPL programs. WSJT-X, JTDX, WSJT-Z, JS8Call, fldigi, and QSSTV are GPL.
- Proprietary modem implementations. VARA, PACTOR, CLOVER, and G-TOR are closed. They stay external TNC bridges in `fathomdigital-rig`.
- Test WAVs, fonts, and lookup tables shipped inside those programs.
- A line-by-line translation of any of the above into Rust.

You may read a protocol paper, an ITU or MIL standard, a TAPR specification, or an author's own protocol description, then write the codec from your understanding of that document. Say which document you used in the mode's module docs and in the pull request.

A mode that exists only as a menu entry in a closed program, with no independent public specification, does not get a catalog row.

New dependencies must pass [`deny.toml`](deny.toml). The allowed licenses are `MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, and `Unicode-3.0`. Copyleft crates fail `cargo deny check`.

Hamlib is LGPL. When CAT grows a Hamlib transport, link it dynamically or talk to `rigctld` as a separate process. Do not vendor it.

## Shared UI and cross-suite improvements

The desktop shell matches the rest of the suite:

- Tauri v2, React 19, Vite 8, Tailwind CSS v4
- IBM Plex Sans and IBM Plex Mono
- Radix primitives and Lucide icons

Themes are System, Deep (`data-theme="deep"`), Night, and Daylight. Token notes for this app are in [docs/shared-ui-spec.md](docs/shared-ui-spec.md).

The GPU waterfall baseline is WebGL2. WebGPU is optional. A software GL rasterizer (llvmpipe and the same class of CPU rasterizer) fails the GPU probe, and the column is drawn on the CPU. One waterfall design serves the suite.

A better DSP primitive, waterfall shader, theme token, or chrome convention is a suite change. Promote it into [`fathomradio/fathom`](https://github.com/fathomradio/fathom), which owns the shared kit and the canonical suite docs. Update the note in this repository in the same change, and name the follow-up. Ship one look across the suite.

## Station, safety, and Raspberry Pi 5

- **Loopback.** Sockets bind `127.0.0.1` only. `0.0.0.0` and LAN addresses are not bind addresses.
- **PTT watchdog.** A transmission arms a watchdog that drops PTT if the transmit path stalls or does not finish. PTT changes only after the operator has started that transmission.
- **Passive receive.** Passive RX never sends PTT. Selecting a mode, decoding, and drawing the waterfall leave the radio unkeyed. The channel probe is an in-tree test tone, and it stays off the air.
- **Spotting.** `fathom-pskreporter` is strictly off by default. Internet spotting, callsign lookups, Winlink network access, and updates stay off until the operator turns that feature on. The app sends no telemetry.
- **Standalone.** When `fathom-stationd` or `fathomlogger` is not running, decoding and the operator UI stay up. A missing station service or logbook is a degraded mode.
- **Raspberry Pi 5.** A Pi 5 is a target machine. A DSP change reports CPU cost in the pull request.
- **Audio, when the device backend lands.** Linux is PipeWire first and still works with PulseAudio, JACK, and ALSA. macOS uses Core Audio. Windows uses WASAPI shared mode.

## Public-release style

Comments say what the code does. They carry no review history, issue shorthand, or a story of an earlier implementation.

Operator-facing text, release notes, and UI copy use generic wording. They do not name other products, people, or teams, and they do not compare FathomDigital with another program. The clean-room section names copyleft and closed programs only as sources that must not be copied.

Fixtures use `N0CALL` and grid `FN31` only. The repository holds no real callsigns, names, street addresses, or coordinates.

## Crate layout

```text
crates/fathomdigital-core     traits, registry, waterfall column
crates/fathomdigital-dsp      Hann, FFT, Goertzel, worker pool
crates/fathomdigital-fec      CRC-16/ISO-HDLC, K=7 rate-1/2 Viterbi
crates/fathomdigital-audio    SPSC ring and capture/playback policy
crates/fathomdigital-rig      CAT, FathomModem TCP host interface, TNC bridge
crates/fathomdigital-modes    catalog and the in-tree channel probe
crates/fathomdigital-server   loopback session API
crates/fathomdigital-wasm     catalog and one waterfall column for the browser
crates/fathomdigital-cli      `fathomdigital version` and `fathomdigital modes`
```

The audio callback only pushes or pops a lock-free ring. That thread takes no locks, does no allocation, and does no decoding.

The only in-tree codec is the channel probe (`probe`). It is an aligned tone used to test the traits. It stays out of the catalog and off the air.

## Shared foundation

The shared crates come from `fathomradio/fathom` at one reviewed commit. `[workspace.dependencies]` in [Cargo.toml](Cargo.toml) pins it with `rev = "…"`, and CI checks out the same commit. When you move the pin, change every `rev` in `Cargo.toml` and the `ref` in [.github/workflows/ci.yml](.github/workflows/ci.yml) together, and record the new commit in the tracking issue.

On Linux, `fathom-audio` builds `cpal`, which needs the ALSA headers: `sudo apt-get install pkg-config libasound2-dev`.

To build against a local checkout of `fathomradio/fathom`, override the pin on the command line and leave `Cargo.toml` unchanged:

```bash
cargo test --workspace --config 'patch."https://github.com/fathomradio/fathom".fathom-rig.path="../fathom/crates/fathom-rig"'
```

Add one `--config` per crate you are changing. A local override is for development only. A pull request moves the pin to a commit on `fathomradio/fathom` and never commits a `[patch]` section.

## Local verification

CI on GitHub runs only for a push to `main`, so these four commands pass on your machine before you open a pull request. Paste the commands and the results in the pull request.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

`cargo deny check` needs cargo-deny. Current releases need a newer compiler than the pinned one to build, so install it with `cargo +stable install cargo-deny --locked`. [rust-toolchain.toml](rust-toolchain.toml) pins Rust 1.83.0.

- A new codec ships with a golden WAV under `crates/fathomdigital-modes/tests/vectors/`, generated by this tree's encoder, plus a text file of the expected decode. Recordings from a GPL distribution stay out of the tree.
- A second check, when you have one, is audio you recorded yourself or audio from an independent generator. The expected text is the message you sent.
- DSP changes that can get slower run the `fathomdigital-dsp` bench (`cargo bench -p fathomdigital-dsp`) and paste before and after in the pull request. Report Pi 5 CPU cost when that machine is on the bench. Otherwise mark it "not tested".
- `nominal_bandwidth_hz` in the catalog is a waterfall width. Replace it when the tone table lands and a test locks the number.

## GitHub-first workflow

All human contributors and AI agents must follow this workflow.

1. Before starting work, find or open a GitHub Issue in the relevant `fathomradio/*` repository. Track all work there, including bugs, feature requests, roadmap items, and handoffs between contributors or agents. Cross-link related issues when work spans repositories.
2. Link every pull request to its tracking issue in the PR description. Use `Refs #N` for partial work or `Closes #N` when merging the PR completes the issue.
3. Update the issue thread as work changes and before each handoff. Include current status, decisions and their rationale, blockers, and concrete next steps. Link relevant PRs and verification results so someone else can resume without private chat history.

Record active TODOs, architecture decisions, and handoff state in the issue or PR. Never leave them only in a local file or private chat. If details live in a PR, summarize them and link the PR from the issue.
