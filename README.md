# <img src="brand/mark.svg" width="34" alt=""> Fathom Radio suite

Free amateur radio programs that share one radio on one computer and work without the internet. Each app also works alone.

[Website](https://www.fathomradio.com) · [Roadmap](docs/roadmap.md) · [Where help is needed](https://github.com/fathomradio/fathomradiosuite/issues/1) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

## Status

**Early development, version 0.1. There are no published packages yet, so the apps are built from source.**

The suite is tested with automated tests, simulated radios and recorded signals, mostly on Linux. Very little has been tried with real equipment: FathomDigital has been used for FT8 on the air, and no other part of the suite has been confirmed there yet. Start with a dummy load, low power and a hand on the radio's own off switch. The [lists of checks](https://github.com/fathomradio/fathomradiosuite/issues/1) say what has to be tried, and results are welcome.

You need an amateur radio license to transmit, and you answer for what your station sends.

## The apps

| App | What it does |
| --- | --- |
| [FathomLogger](apps/fathomlogger/README.md) | The logbook: contacts, awards, contests, spots, a map, and logs shared between computers. Desktop app and command line. |
| [FathomCW](apps/fathomcw/README.md) | Decodes every Morse signal in the passband at once, and sends when you allow it. Desktop app, browser page, and a listener for a computer without a screen. |
| [FathomDigital](apps/fathomdigital/README.md) | Digital modes: FT8, FT4, RTTY, PSK, packet, pictures, Winlink messages and more. Desktop app and command line. |
| [FathomModem](apps/fathommodem/README.md) | A data modem for files and messages over radio, with a published [signal description](apps/fathommodem/docs/waveform.md). Command line. |
| [FathomSDR](apps/fathomsdr/README.md) | Listens with software-defined radios and to I/Q recordings. It never transmits. Command line and browser page. |
| [FathomSatellite](apps/fathomsatellite/README.md) | Satellite passes, Doppler correction and supervised tracking. Command line and browser page. |

`fathom-stationd`, the station program, owns the radio, so that several apps can use it at the same time. It is optional.

## Build and run

You need [stable Rust](https://rustup.rs), [Node 24](https://nodejs.org) and a C compiler. On Debian or Ubuntu:

```bash
sudo apt-get install -y build-essential pkg-config libasound2-dev libhamlib-dev libudev-dev
```

The desktop windows also need the WebKitGTK headers:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libsoup-3.0-dev librsvg2-dev libayatana-appindicator3-dev libssl-dev \
  libpipewire-0.3-dev libjack-jackd2-dev libclang-dev
```

Then, for example:

```bash
git clone https://github.com/fathomradio/fathomradiosuite
cd fathomradiosuite
npm ci

# The logbook in a window
npm run build -w fathomlogger-web
cargo run -p fathomlogger-desktop

# Digital modes in a window. Settings, Audio, Test signals tries it without a radio.
npm run build -w fathomdigital-web
cargo run -p fathomdigital-desktop

# Programs for the terminal
cargo run -p fathom-stationd -- --help
cargo run -p fathomsatellite-cli -- --help
cargo run -p fathomsdr-cli -- --help
cargo run -p fathommodem -- --help
```

FathomCW also needs its decoder built for the browser first: see [building from source](apps/fathomcw/README.md#building-from-source), which covers macOS and Windows as well. Each app's README has the rest, with the Debian and RPM packages.

## How it is built

| Folder | What it is |
| --- | --- |
| [apps](apps) | The six apps, each with its own README, roadmap and contributing guide. |
| [crates](docs/shared-code.md#crates) | Shared Rust code: radio control, audio, signal processing, callsigns, ADIF, and the station program. |
| [packages](docs/shared-code.md#packages) | Shared web code: theme, controls, waterfall and map. |
| [docs](docs) | The [station API](docs/station-api.md), guides, checklists and the roadmap. |
| [website](website/README.md) | www.fathomradio.com. |

Code that more than one app needs belongs in `crates` or `packages`. Everything else stays in its app. `scripts/check.sh` runs the checks of one part, the same ones that run on GitHub.

## Safety and privacy

- **One owner of the transmitter.** An app that wants to send asks for a lease. A watchdog ends a key that is held too long, and the key is released when a program stops, crashes or loses its connection.
- **Receiving never keys the radio.** Nothing sends by itself: an operator starts each transmission, each session and each run of a repeated CQ. FathomModem answers a call by itself only when it was started with `--answer`.
- **Local by default.** Programs listen on this computer only. [Access from a private network](docs/private-network.md) is off until you turn it on, and each device needs your approval.
- **No telemetry and no account.** Lookups, uploads, spots and the check for updates stay off until you turn them on. [Connections](docs/internet.md) lists them.

[Security](SECURITY.md) says how to report a problem in private.

## License

The source is under the GNU General Public License, version 2 or later: [LICENSE](LICENSE). Built programs contain Apache-2.0 libraries and are distributed under version 3 or later. [NOTICE.md](NOTICE.md) has the copyright notice and credits the work of others that the suite uses.
