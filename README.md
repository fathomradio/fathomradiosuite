# <img src="brand/mark.svg" width="34" alt=""> Fathom

[Suite branding](brand/README.md)

[Suite roadmap](docs/roadmap.md)

Shared foundation for the GPL-licensed Fathom Ham Radio Suite.

This repository holds the crates and the web packages that more than one Fathom app uses: radio control, audio, DSP, FEC, callsigns, ADIF, an optional spot uploader, the loopback bus, the station daemon, and the shared theme, UI, waterfall, and map. The operating apps stay in their own repositories.

## Suite

| Repository | Owns |
| --- | --- |
| [fathomradio/fathom](https://github.com/fathomradio/fathom) | Shared Rust crates, the shared UI, theme, waterfall, and map, `fathom-stationd`, and these docs. |
| [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw) | CW only: the multi-channel skimmer and decoder, the local telnet spot server, and the CW desktop shell. |
| [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem) | The lean HF data modem and TNC transport. Raw TCP `8300` command, `8301` data, `8302` KISS, `8303` native JSON. |
| [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital) | Human-facing digital QSO and messaging modes, on the modem's host interface. |
| [fathomradio/fathomlogger](https://github.com/fathomradio/fathomlogger) | The system of record: SQLite with WAL and FTS5, lossless ADIF, awards, spots, and the sync queue. |
| [fathomradio/fathomsdr](https://github.com/fathomradio/fathomsdr) | Planning virtual receivers within an I/Q capture. |
| [fathomradio/fathomsatellite](https://github.com/fathomradio/fathomsatellite) | Satellite pass visibility and Doppler calculations. |
| [fathomradio/fathomradio.com](https://github.com/fathomradio/fathomradio.com) | Public website and release listings. |

A cross-suite improvement lands here. CW stays in `fathomcw`. Modem transport stays in `fathommodem`. Operator chat and messaging stay in `fathomdigital`. The log stays in `fathomlogger`.

## Crates

| Crate | Role |
| --- | --- |
| `fathom-rig` | [FathomRig](docs/fathomrig.md) experimental native CAT, rigctld, Kenwood over TCP or serial, dynamically loaded Hamlib, and XML-RPC. A QSY that follows band memory mode changes. A passive read and tune API for every transport, and `CatWatch`, a background poller with reconnect and a change feed. Link strings such as `kenwood:/dev/ttyUSB0,9600`, with every network host kept on loopback. PTT watchdog, RAII key guard, release on panic and on signal. Managed `rigctld` is off unless the operator turns it on; `RigctldManager` supervises it on loopback, with restarts and failure reasons. A managed rigctld never outlives the app, even after a SIGKILL. |
| `fathom-audio` | `cpal` device I/O and a lock-free `SpscRing`. The audio callback only pushes or pops the ring and adds to atomic counters. Hosts and their devices can be listed, described and chosen, by id when two cards share a name. On Linux that is ALSA, plus PipeWire, PulseAudio and JACK with the `pipewire`, `pulseaudio` and `jack` features (cpal 0.18, Rust 1.85 or later). An input can open at a rate the device lists, as mono or as interleaved I/Q pairs. An output plays one sound to every channel, or with `open_output_pairs` its own to each ear. Samples that did not fit, stalls and backend faults naming the device (an unplugged device) are reported outside the callback through `StreamHealth` and `StallWatch`, which allows longer for the first audio than between callbacks. Sound-server devices are listed with the server's name. A device on a server that would resample is offered and opened at its own rate only, and a busy device can be retried for a set time. On Linux the `alsa-direct` feature reads a card through `plughw` with rate conversion off, so a rate the card cannot run at is refused rather than stretched. |
| `fathom-dsp` | Windows, a power-of-two FFT and spectrum helper, FIR design, and a resampler. FFT plans hold f64-computed twiddles and the bit-reversal order. |
| `fathom-fec` | Soft-decision K=7 Viterbi (rate 1/2, polynomials 171 and 133). |
| `fathom-callsign` | Callsign normalization, `cty.dat` and `cty.csv` DXCC / CQ / ITU lookup, and a loader for a `Master.scp` file the operator supplies. |
| `fathom-adif` | Lossless ADIF 3.1.8. POTA references are written as `SIG` / `SIG_INFO` and as `POTA_REF` / `MY_POTA_REF`. |
| `fathom-pskreporter` | Spot uploader. Strictly off until the operator turns it on. |
| `fathom-ipc` | Loopback frames for rig state, PTT leases, dial and split, spots, QSOs, and audio metadata. WSJT-X UDP codec, both directions. A missing station opens a standalone link. |
| `fathom-stationd` | The process that owns CAT, PTT, and audio. One transmit lease. `--panel` shows it in a browser on this computer. Managed `rigctld` is off unless the operator asks. Reports the clock offset from GPS time or an entered value, without reading position. |
| `fathom-gateway` | Lets devices the operator accepted see the station from a private network, and tune when allowed. Part of `fathom-stationd`, off by default, and never able to key. How to use it from elsewhere is in [docs/private-network.md](docs/private-network.md), and the rules are in [docs/gateway-design.md](docs/gateway-design.md). |
| `fathom-pairing` | Accepts devices with a one-time code and talks to them over TLS on a private network. Knows nothing of the radio. Used by the gateway and for club log sync. |
| `fathom-client` | The application side of `fathom-stationd`: a session that falls back to standalone, the transmit lease as a `Ptt` to wrap in a `PttSwitch`, and the station report. The [station API](docs/station-api.md) is versioned; `station-watch` is a read-only sample client. [Plugins](docs/plugins.md) says how other programs join. |
| `fathom-voice` | Plays an operator's recorded messages to the radio when an app asks, and keys by voice (VOX) or while a pedal is held, as long as an app keeps it armed. With `--live` it also sends the voice of a paired device. All of it is under the station's transmit lease. Starts only with `--send`; see [Voice sending](docs/station-api.md#voice-sending) |
| `fathom-update` | Tells the operator that a newer version of an app is out, and keeps track of downloading and installing it. Off by default; then one question a day to fathomradio.com, holding nothing about the operator. Test versions on request, older ones for going back by hand. `UpdatePanel` in `@fathom/ui` shows it. See [new versions](docs/updates.md). |
| `fathom-instance` | Named copies of a desktop app side by side, each with its own data folder. Starting one that runs already shows its window. |
| `fathom-applog` | A desktop app's log for diagnosis: a few small files in its own folder, and the newest lines for its help page. Nothing is sent. |
| `fathom-recordings` | One list of the recordings that the apps made on this computer. An app adds a note when a recording is complete. The files stay where they are, and nothing here moves, changes or deletes one. See [recordings](docs/recordings.md). |
| `fathom-stream` | Receive-only I/Q and audio streams between programs on one computer: a versioned handshake, blocks that carry their tuning and UTC, a loopback server with a bounded queue for each client, and the client. See [receive streams](docs/receive-streams.md). |
| `fathom-receivers` | SDR receivers that FathomSDR and FathomCW read: a KiwiSDR over the network, and, with the feature `soapy` and the SoapySDR library, those it has a driver for. Receive only. The feature `made-up` has a KiwiSDR on this computer for tests. |
| `fathom-netaudio` | A program that brings receive audio from a private network to the apps here, sends a receive stream to others, and takes sound to a network radio while the station has it keyed: RTP with descriptions and announcements, linear or as G.711, VBAN streams, and plain samples over TCP. It keeps the length of what was lost. See [docs/network-audio.md](docs/network-audio.md). |
| `fathom-suitecheck` | Runs `fathom-stationd` and the suite apps against a fake rigctld and reports what reached the radio. See [docs/compatibility.md](docs/compatibility.md#suite-check). |

## Packages

React 19, Vite 8, Tailwind CSS v4, IBM Plex Sans and IBM Plex Mono, Radix, and Lucide.

| Package | Role |
| --- | --- |
| `@fathom/theme` | System, Deep (`data-theme="deep"`), Night, and Daylight, and the design tokens. |
| `@fathom/ui` | Shared controls and layout tokens, and a reader for a manual inside an app: `articles` takes a README apart, and `Manual` shows it with a search and the last reading position. `SupportReport` makes a report that leaves out calls, names, grids, addresses, files and accounts, for the operator to read and pass on. |
| `@fathom/waterfall` | WebGL2 waterfall. WebGPU is an optional probe with the same history layout. |
| `@fathom/map` | FathomMap, offline. Maidenhead cells, range and bearing, short and long paths, the greyline, and a keyboard-accessible station list. `@fathom/map/geo` and `@fathom/map/stations` need no DOM. See [its README](packages/map/README.md). |

Themes are System, Deep, Night, and Daylight. The page background token is `--color-abyss`. Deep is the built-in dark palette. Night is red and dim. Daylight is the high-contrast bright-room palette. The GPU waterfall baseline is WebGL2. A software GL renderer is refused. WebGPU is optional and uses the same ring of rows, per-row dB range, and 256-color palette.

## Safety

Listeners and CAT clients use `127.0.0.1` (or another loopback address). `fathom-stationd` binds `127.0.0.1:7311` unless told another loopback port. Its optional gateway is the one listener on a private address, and only when the operator names that address. The WSJT-X UDP socket, when opened, binds `127.0.0.1` only (port 2237 unless told otherwise) and a datagram never keys the radio. One process owns the rig and PTT. A key is held by a guard, ended by the PTT watchdog, and released on panic and on SIGINT or SIGTERM. A disconnect or an expired lease unkeys as well. Managed `rigctld` is off by default; when it is started it binds `127.0.0.1` only. A passive receive path reads the dial and the mode. It does not send PTT and it does not send the rigctl `t` command. If the station or the radio is down, open returns a standalone link and the receiver keeps running. Hamlib stays a shared library loaded at runtime, or a separate `rigctld`. It is not vendored and it is not a Rust crate. The spot uploader sends nothing until it is configured.

## Outside code

The license is GPL-2.0-or-later. Code from other projects may be reused with credit when its license allows that. [Contributing](CONTRIBUTING.md#outside-code) has the rules. `deny.toml` is the allow list for third-party crates: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, Unicode-DFS-2016, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later. `cargo deny check` must pass.

## Build

```bash
cargo test --workspace
npm ci
npm run typecheck
npm run build
```

The audio crate links the system sound library (`libasound` on Linux). Install `pkg-config` and `libasound2-dev` before building there.

## Linux packages

`scripts/package.sh` builds the station as Debian, RPM and Arch packages and portable archives for x86-64, ARM64 and ARMv7, and writes them with their checksums to `target/packages`. They need glibc 2.31 or newer: Debian 11, Ubuntu 20.04, Fedora, openSUSE Leap 15.3, RHEL 9, Arch and Raspberry Pi OS 11 onwards. A Raspberry Pi 1 or Zero (ARMv6) is not supported. [The package's own text](packaging/README.md) says how to install, start, update and go back. Installing starts nothing.

## Verification

See [Contributing](CONTRIBUTING.md#workflow) for the workflow and [all pre-PR checks](CONTRIBUTING.md#local-verification).

## License

The source is under the GNU General Public License, version 2 or later: [LICENSE](LICENSE). Built programs contain Apache-2.0 libraries and are distributed under version 3 or later. [NOTICE.md](NOTICE.md) has the copyright notice and the parts under other licenses.
