# Fathom

Fathom copies every Morse signal in a receiver passband at the same time. Each carrier keeps its own speed, whether it was sent by machine, paddle, or straight key, from about 12 to 48 WPM.

The decoder is one Rust crate. The browser runs it as WebAssembly. The Mac and Windows apps are a desktop window around that same page. A Raspberry Pi or any other Linux machine runs the headless listener, which serves the page and a telnet spot port.

## Operating

Everything you set is kept between runs. **Settings** (or `S`) opens one drawer with tabs for Station, Radio, Decoder, Spots & alerts, Waterfall, Display, and Backup. `?` shows every key.

| Key | Does |
| --- | --- |
| `↑` / `↓` | Hop to the next station up or down the band |
| `Enter` | Tune the radio to the followed station |
| `←` / `→` | Nudge RIT (or the dial with no radio); Shift for a bigger step |
| `Esc` | Stop following, or close a panel |
| `L` | Listen to the followed station |
| `Ctrl+↑` / `Ctrl+↓` | Widen / narrow the Listen filter |
| `C` | Copy its call for your logger |
| `R` | Start or stop recording |
| `Space` | Pause the waterfall |
| `+` / `-` / `F` | Zoom in, zoom out, fit to the passband |
| `[` / `]` | Previous or next band |

- **Bands.** The band buttons go to the last frequency you used on that band, or its CW end the first time. With a radio connected they tune it; without one they set the dial label.
- **Clicks.** A single click tunes by default. Set Spots & alerts › Single click to "Only follows the station" if you only want a double-click or `Enter` to move the radio.
- **Watch list.** Calls or patterns (`W1AW`, `K3L?`, `VP8*`, `#` for comments). A confirmed spot of a watched call is starred, beeps, raises a banner, and can raise a desktop notification. The same call on the same kHz stays quiet for 10 minutes.
- **Spot filters.** CQ only, minimum SNR, and a WPM range, on top of the band, call, and confirmed filters.
- **Band plan.** Settings › Waterfall draws band edges, the CW segment end, QRP, FT8 and NCDXF beacon frequencies. Pick your IARU region (1, 2 or 3; Region 3 ends CW at 3535 and 7030 kHz) or Contest, which runs CW up to each band's FT8 frequency. **Decode only CW segments** (off by default) drops stations above the CW end: no label, copy, spot, alert, telnet spot or PSK Reporter report. 60 m, 2 m and frequencies outside the bands are never dropped.
- **Themes.** System is the default. On Linux it reads your Qt 6/5 colours (qt6ct, qt5ct, or KDE's kdeglobals) or your GTK 4/3 theme (GNOME's light or dark and accent, `settings.ini`, then the theme's `gtk.css`). On Windows, macOS, and in a browser it follows the OS light or dark setting and accent colour. Deep, Night (red, for dark-adapted eyes), and Daylight are always there. Text size, copy text size, spots pane side and width, and the spectrum strip and copy cards can all be changed.
- **Start-up.** Open in the mode you used last, always Live, or always Offline, and optionally start the input straight away.
- **Backup.** Export every setting to a JSON file and import it on another machine. The listener API token is never exported.

## Offline

Offline mode does not need a radio. Open a recording and Fathom copies it in the browser.

| File | How it is read |
| --- | --- |
| WAV (8, 16, 24-bit PCM, 32-bit float, mono or stereo) | Rust |
| MP3, FLAC, Ogg Vorbis | Rust (Symphonia) and, in the browser, the platform audio decoder |
| AAC / M4A | The browser's audio decoder |
| Raw signed 16-bit or float PCM (`.s16`, `.pcm`, `.f32`) | Rust. Set the sample rate in the Offline bar |
| Complex IQ (`.cf32`, `.cs16`, `.cu8`) | Rust. Set the sample rate; the file is the passband around the dial |
| Stereo I/Q WAV (left I, right Q) named `*-iq.wav`, `*_IQ.wav`, `*_RF.wav`, or `*baseband*.wav`, or tagged `CHAN=I/Q` by Fathom | Rust. Fathom's own recordings, HDSDR, and SDR# |

A dial in the file name (`7025.000kHz`, HDSDR's `7025kHz`, or SDR#'s `7025000Hz`) sets the dial when no radio is connected.

The headless listener accepts the same upload:

```bash
curl -s -X POST --data-binary @recording.wav \
  'http://127.0.0.1:8787/api/offline?format=auto&dialKhz=7000'
```

## What the tests lock in

One 8 kHz recording puts six stations on the air together:

| Audio | Speed | Fist | Station |
| --- | --- | --- | --- |
| 430 Hz | 12 WPM | straight key | W4AXAA |
| 880 Hz | 18 WPM | paddle | N4AXZR |
| 1340 Hz | 22 WPM | machine | W1AW |
| 1780 Hz | 27 WPM | paddle, slow fade | NQ4AXZI |
| 2240 Hz | 35 WPM | straight key | K3AXLR |
| 2720 Hz | 48 WPM | machine | K7AXSS |

Machine text has to match at 95% of characters, a paddle at 85%, a straight key at 80%. The faded paddle still has to keep the word `DE`.

```bash
cargo test --workspace
```

## Layout

```
crates/fathom-core     decoder, fists, offline file loader, WAV, cluster lines
crates/fathom-rig      Hamlib, rigctld, Kenwood TS-2000, and flrig XML-RPC
crates/fathom-wasm     the same decoder for the browser
crates/fathom-server   HTTP UI, telnet spots, sound card, rtl_tcp
web/                   the shared waterfall UI
src-tauri/             macOS and Windows shell around that UI
```

Hamlib is LGPL-2.1-or-later and is linked dynamically. Fathom itself is MIT.

## Build the browser

Requires Rust and Node 22.

```bash
sudo apt-get install -y libhamlib-dev pkg-config libasound2-dev   # Linux
cargo install wasm-bindgen-cli --version 0.2.100 --locked
rustup target add wasm32-unknown-unknown
./scripts/build-wasm.sh
cd web && npm ci && npm run dev
```

The dev server is [http://127.0.0.1:43117](http://127.0.0.1:43117). Choose **Offline**, then open or drop a recording.

## Desktop (macOS and Windows)

**Live I/Q.** Set Format to I/Q (stereo) in the Live bar to read an SDR sound card or a radio's I/Q output (left I, right Q) instead of receiver audio. The waterfall then shows the whole sample-rate span, with stations on both sides of the dial, which is the centre. If the band looks mirrored, tick Swap I/Q. Listen is for receiver audio only.

**Listen.** Press Listen (or `L`) to hear the followed station through a filter from 20 to 700 Hz wide (or Wide). While you listen, the filter is drawn on the waterfall: drag either edge to set its width, turn the mouse wheel over it to step it, or press `Ctrl+↑` / `Ctrl+↓`. The width is saved. With AGC ticked (the default) the station is levelled after that filter, so a loud neighbour cannot pull it down, and loud and weak stations sound alike. The AGC looks 5 ms ahead, so the first dit of a loud station does not thump; it holds its gain for a second through the gaps, so the noise does not swell between dits; then it climbs back slowly, and hopping to another station starts it afresh. It never adds more than 60 dB, so an empty band stays quiet. Untick AGC to hear the true levels.

**Record.** While the input runs, Record saves it to a 24-bit WAV, stereo for I/Q. The file is named with the UTC time and the dial (`fathom-20261206-0612Z-7025.000kHz-iq.wav`), and a LIST/INFO chunk inside it carries the same facts as tags: `CALL` (your call, when set), `QTH` (your PSK Reporter grid, when set), `QRG` (dial or I/Q centre in kHz), `CHAN` (`I/Q` or `audio`), plus `ICRD` and `ISFT`. Offline reads the tags first, so a renamed recording still reopens as I/Q on its dial. **Play last** opens the newest recording in Offline without a trip through Downloads; **Loop** repeats it and **Info** shows its format and tags. A recording stops by itself at 400 MB, about 46 minutes of 48 kHz audio or 23 minutes of I/Q.

The desktop app is the web UI in a native window. The decoder still runs as WebAssembly, so a Mac build and a Windows build are the same page. The shell links libhamlib. On macOS, `brew install hamlib pkg-config`. On Windows, download [hamlib-w64-4.7.2.zip](https://github.com/Hamlib/Hamlib/releases/download/4.7.2/hamlib-w64-4.7.2.zip) and extract it so `libhamlib-4.dll` is at `hamlib/hamlib-w64-4.7.2/bin/libhamlib-4.dll`. The NSIS installer copies every DLL in that folder next to `Fathom.exe`. Install [Rust](https://rustup.rs) and Node, then the Tauri CLI:

```bash
cargo install tauri-cli --version "^2"
./scripts/build-wasm.sh
cd web && npm ci
cd ../src-tauri
cargo tauri build
```

`cargo tauri dev` opens a window against the Vite server. The **Radio** button in that window tests a link and saves it to `~/.config/fathom/cat.toml`. `FATHOM_CAT` still overrides the saved link. A click in the window tunes whichever one is active. The window size and position are restored on the next launch (`tauri-plugin-window-state`). Release bundles land in `src-tauri/target/release/bundle/`. On macOS that is a `.app` / `.dmg`. On Windows it is an `.msi` / `.exe`. Cross-compiling those installers needs to happen on the matching OS.

CI builds unsigned macOS and Windows bundles. Nothing is signed or notarized yet.

The Mac bundle asks for the microphone. `src-tauri/Info.plist` supplies `NSMicrophoneUsageDescription`, and `src-tauri/Entitlements.plist` grants `com.apple.security.device.audio-input` so a hardened-runtime build can open the input. Without those, the desktop window's microphone button fails before any device is listed.

## Linux and Raspberry Pi listener

```bash
sudo apt-get install -y libhamlib-dev pkg-config libasound2-dev
./scripts/build-wasm.sh
cd web && npm ci && npm run build && cd ..
cargo build -p fathom-server --release
sudo cp target/release/fathom /usr/local/bin/fathom
sudo cp packaging/fathom.toml /etc/fathom.toml
./target/release/fathom serve --config /etc/fathom.toml
```

`fathom serve` with no flags also reads `/etc/fathom.toml` when that file exists. Every CLI flag overrides the same key in the file. The keys match the flags (`dial_khz`, `audio`, `cat`, `api_token`, and the kebab-case aliases such as `dial-khz`).

Open `http://<pi>:8787`. The page follows `/ws`, so `--audio` and `--rtl-tcp` paint a live waterfall, the carriers, and the spots. Spots are also on telnet port 7300. See below for N1MM+ and the RBN Aggregator. A line looks like:

```
DX de N0CALL-#:   7000.4  W1AW          24 dB  18 WPM CQ        VALID 1730Z
```

### Sound card

```bash
fathom serve --audio --web web/dist --dial-khz 7000
# or a named device. DAX and AetherSDR virtual inputs are just device names:
fathom serve --audio --audio-device "DAX Audio RX 1" --web web/dist
```

The Live page has an Input menu. In a browser or the desktop window it lists the sound cards and turns off echo cancellation, noise suppression, and auto gain so they don't squash CW. The choice is remembered, and if the input disappears the page reopens it when it comes back. A page served by `fathom serve` takes its dial and tuning from `/api/session`.

When the page is served by `fathom serve`, that menu lists `GET /api/devices` instead. Choosing one calls `POST /api/audio/device` with `{"device":"DAX Audio RX 1"}` (an empty `device` is the default input) and the listener moves to that sound card without a restart. `/api/session` reports the open device as `audioDevice`. A listener that is reading stdin or `rtl_tcp` refuses the switch. `--audio-device` still accepts a substring; the menu sends the full name, and an exact name wins.

Any other program can pipe signed 16-bit mono PCM:

```bash
arecord -q -f S16_LE -c 1 -r 8000 | fathom serve --raw-s16 --sample-rate 8000 --web web/dist
```

### CAT, without tying Fathom to one SDR app

A receiver here is a CAT address plus an audio device. These dialects cover the programs that already publish a port per slice:

| Link | Who already speaks it |
| --- | --- |
| `rigctld:127.0.0.1:4532` | AetherSDR's Rigctld dialect, `rigctld`, other NET rigctl ports |
| `hamlib:2036@127.0.0.1:7809` | Slice Master TCP CAT and SmartSDR CAT (Hamlib's Flex 6xxx model) |
| `kenwood:127.0.0.1:5001` | AetherSDR's TS-2000 dialect, SmartSDR CAT, most loggers |
| `hamlib:3073@/dev/ttyUSB0,115200` | A serial rig via Hamlib (3073 is an IC-7300; `1` is the dummy rig) |
| `flrig:127.0.0.1:12345` | flrig's XML-RPC server (that port is flrig's default) |

```bash
fathom serve --cat 'rigctld:127.0.0.1:4532' --audio --audio-device "AetherSDR DAX 1" --web web/dist
```

The **Radio** button picks a rig from the presets (rigctld, Kenwood over TCP or serial, Hamlib including Flex model 2036, flrig, or none). flrig asks for a host and port; the defaults are `127.0.0.1` and `12345`. Test connection reads the frequency and mode. Apply switches CAT without a restart and writes `cat` in the config file (`/etc/fathom.toml`, `--config`, or `~/.config/fathom/cat.toml` in the desktop window). `FATHOM_CAT` still overrides the saved link. The dial box follows the VFO while CAT is connected.

The dial and mode are read from the radio about once a second, including flrig (`rig.get_vfo` returns hertz as a string, `rig.get_mode` returns the mode name). `SKIMMER/SETT` reports that same dial and band, including 60 m. A click, a spot, `POST /api/rig/qsy`, and `SKIMMER/QSY` set that VFO with the same pitch offset as the other backends (`rig.set_frequency` takes hertz as an XML-RPC double). While CAT is connected, the RIT box stays a local offset and does not move the VFO. If the rig is off at startup, or the socket closes, Fathom keeps running and reconnects with backoff. A connect gives up after 300 ms, on a background thread, so a closed port (Windows will sit in SYN-SENT instead of refusing immediately) cannot freeze the window, the microphone, or the waterfall. The header says CAT disconnected until the radio answers. flrig needs no extra library on Windows, Mac, or the Pi. `GET /api/health` reports the source, the sound card, CAT (`off`, `reconnecting`, or `connected`), telnet, and how long ago the last sample arrived. `GET /api/rig` is the same CAT snapshot.

`POST /api/rig/frequency` with `{"frequencyHz": 14025000}` moves it.

Spot frequency is not “dial plus the audio tone.” It uses the sidetone (default 600 Hz, `--pitch-hz`), the sideband (`--sideband cw|cw-r|usb|lsb|auto`), and how that radio reports its dial (`--dial-reference auto|carrier|suppressed`). Auto is a carrier dial for CW and CW-R — Kenwood TS-2000, Icom, Yaesu, and Hamlib’s Flex 6xxx model 2036 — and a suppressed-carrier dial for USB and LSB. A radio that still reports the BFO while it is in CW needs `--dial-reference suppressed`. IQ and rtl_tcp spots are the center plus the baseband offset; the pitch is only used when a click retunes that center so the station lands on the sidetone. Published spots are rounded to 0.1 kHz. The same numbers go to the spot list, the telnet port, and the page.

Click a waterfall trace, the spectrum, or a spot row. The listener sends the QSY on the CAT port (`POST /api/rig/qsy`). The desktop window does the same when `FATHOM_CAT` is set to one of the links above. A browser tab with no radio copies the frequency and says so. Shift-click centers the waterfall zoom on that frequency and does not zero-beat. Arrow keys nudge 10 Hz, and shift-arrow nudges 50 Hz. While CAT is connected that nudge is RIT and does not move the VFO. The RIT box is the same offset.

The copy pane can pause, clear, and lock one channel so it stops following. The spot list sorts by column, filters by band, call, or confirmed state, drops rows older than the TTL, and exports the rows on screen to CSV or a basic ADIF file.

### Spot quality

A call is published on telnet, and marked confirmed in the spot list, after enough independent copies land within ±0.2 kHz. The default is 2 copies inside 10 minutes (`--copies 2 --confirm-secs 600 --confirm-khz 0.2`). Repeating the call in one transmission counts. Decoding that same audio again does not. Unconfirmed decodes stay in the list, dimmed, and are not sent to port 7300.

An upload to `/api/offline` or `/api/analyze` is decoded for the caller only. It is not a cluster spot and it is not written to the telnet log. The log itself keeps 30 minutes and at most 500 lines. A new telnet login is sent the last 10 of those; `SH/DX` can ask for more. That is the same shape as CW Skimmer Server, which does not dump its whole history on connect.

Telnet lines carry SNR, WPM, an activity tag, and a quality tag. The columns are the ones a local skimmer client already splits: spotter from column 7 up to `:`, frequency in columns 17–24, call in 27–38, comment in 40–69, time in 71–74.

```
DX de N0CALL-#:   7000.4  W1AW          24 dB  18 WPM CQ        VALID 1730Z
```

The activity word is `CQ` for a station calling CQ or TEST (including `CQ DX`), `DE` for a station answering someone (`K1JT DE N4AXZR`, as CW Skimmer marks it), `DX` when the copy has `DX` but no CQ, and `BEACON` or `NCDXF` for beacons. Whatever the station sent last wins: an answer after a CQ is `DE`, a CQ after an answer is `CQ`. The page's spot list uses the same rules (it shows `→ K1JT` for an answer). NCDXF beacon calls are tagged `NCDXF`. The quality word comes from the copy ledger:

| Tag | When it is sent |
| --- | --- |
| `VALID` | The call met the copy count, or it is in Master.scp, and it is still on its frequency |
| `BUSTED` | A one-character miss of a call already confirmed on that frequency |
| `QSY` | A confirmed call showed up again farther away than `--confirm-khz` |

`VALID` and `QSY` are sent by default. `BUSTED` is held back until the client asks for it.

### N1MM+ and the RBN Aggregator

**In the desktop app (Windows and macOS)** the same port runs inside the app, on `127.0.0.1:7300`, whenever the app is open. Set your call under Settings → Station → Logger feed; it is saved to `~/.config/fathom/spots.toml`. The status line there shows how many loggers are connected and how many spots went out. Each confirmed station is sent once every ten minutes, or again if it moves more than 1 kHz. `SKIMMER/QSY` from the logger turns the radio through the app's CAT link. To serve another computer on your network, set Port address to `0.0.0.0:7300` there (and a password, which loggers are asked for after the call). Both are saved in the same file and take effect at once; loggers already connected stay on. `FATHOM_TELNET=0.0.0.0:7300`, set before starting the app, still fixes the address.

Port 7300 stays on this machine. Fathom does not connect to the public Reverse Beacon Network or to any other cluster, and it does not forward spots.

The session starts with:

```
Welcome to the Fathom telnet cluster port!
Fathom 0.1.0  spotter N0CALL-#
Please enter your callsign:
```

The spotter is `--call` plus `-#` (`--call N0CALL` sends `N0CALL-#`). After the callsign the client gets `W1AW de FATHOM <date> <time>Z Fathom >`. Set `--telnet-password` only if you also type that password in the logger; otherwise the port asks for the callsign and nothing else. `--grid` and `--qth` are reported by `SKIMMER/SETT` and can be left empty. The socket uses TCP keepalives (30 seconds idle, then every 10 seconds).

### PSK Reporter (off by default)

Fathom never reports to PSK Reporter unless you turn it on. In the desktop app it is Settings → Station → PSK Reporter (your spot-port call plus a grid square). On the listener pass `--psk-reporter --grid FN42` (with a real `--call`), set `psk_reporter = true` in the config file, or turn it on from the page. When on, confirmed calls go to `report.pskreporter.info` as mode CW with frequency, SNR and time, in one datagram at most every five minutes; each call at most once per five minutes and once an hour on the same band. Busted calls are never sent. A settings backup does not carry this switch, so a restored computer starts with it off.

Commands, any mix of case:

| Command | What it does |
| --- | --- |
| `SH/DX` or `SH/DX 10` | Replay the latest spots this client is allowed to see |
| `SET/SKIMMERQUALITY VALID` | Only `VALID` spots. Also `BUSTED`, `QSY`, `VALID,QSY`, or `ALL` |
| `SET/FILTER CQ` | Only spots tagged `CQ`. `SET/FILTER ALL` clears that |
| `SKIMMER/SETT` | Callsign, grid, QTH, version, dial, and band. The Aggregator sends this |
| `SKIMMER/QSY 14025.0` | Acknowledges a tune request |
| `SKIMMER/STATUS S51WO 14017.0 DUPE` | Colors that call on that band in Fathom's waterfall and spot list. Codes as in CW Skimmer: `DUPE` (gray, struck out), `NEWCTY` or `BNDCTY` (new country, red), `NOTCFM` (worked, not confirmed, blue); any other code clears it. A logger's color wins over Fathom's own contest guess |
| `SKIMMER/STOP`, `SKIMMER/START` | Hold spots back from every client, then let them through again. Decoding keeps running |
| `SKIMMER/AUDIOIF`, `SKIMMER/LO_FREQ` | Answered with a note: Fathom has no SoftRock input to change |
| `BYE` | Closes the session |

**N1MM+ Logger+.** Open the Telnet window, edit the cluster list, and add `127.0.0.1:7300`. Put your call in the logon field. N1MM reads `Please enter your callsign:` and then the `DX de` lines. Spots from this port show the `-#` skimmer mark. Do not also point that entry at a public RBN node if you only want Fathom.

**RBN Aggregator.** On the Connections tab, set the primary skimmer host to `127.0.0.1` and the port to `7300`, and use a real callsign. Leave the RBN server host empty and do not enable forwarding. Aggregator sends `SKIMMER/SETT` after login; Fathom answers with `Callsign=`, `Grid=`, `QTH=`, `Soft=Fathom`, and the dial. That answer is only so Aggregator will accept the local port. It is not a connection to the network.

### Master.scp

A Super Check Partial `MASTER.SCP` file is optional. Fathom does not download it. Calls in the file confirm after `--master-copies` (default 1). Calls that are not in it still need `--copies`.

Put the file at `data/MASTER.SCP` and it is picked up on startup, or pass the path. Replace the file and restart to update it:

```bash
mkdir -p data
curl -L -o data/MASTER.SCP https://www.supercheckpartial.com/MASTER.SCP
fathom serve --master-scp data/MASTER.SCP --web web/dist
```

`data/MASTER.SCP.example` shows the shape. In the browser, use the Master.scp button and choose the file; it stays in the tab.

A call that is only the same letter repeated (`E1EEEE`) is dropped. A one-character miss on the same frequency is folded into the likelier call — the one in Master.scp, otherwise the stronger copy — instead of spotting both. Two calls that are both in the file are left alone.

### rtl_tcp

```bash
rtl_tcp -a 127.0.0.1 -p 1234
fathom serve --rtl-tcp 127.0.0.1:1234 --center-hz 14025000 --rtl-rate 240000 --web web/dist
```

The default center is 14.025 MHz, in the 20 m CW segment. `--rtl-gain`, `--rtl-agc`, `--rtl-direct` (0 off, 1 I, 2 Q), and `--rtl-ppm` set the tuner. Direct sampling defaults to the Q branch. The same controls are on the live bar and in the config file. The 240 kHz stream is low-pass filtered and then decimated to the center 24 kHz. If the socket drops, Fathom connects again with the same backoff as CAT. A sound card that disappears is opened again the same way; `/api/health` shows `reconnecting` until it returns. A wider stare, and SoapySDR, are the next input behind the same IQ decoder.

### Boot on a Raspberry Pi

The listener is fine to start at boot, including when the radio is still off.

```bash
sudo cp packaging/fathom.toml /etc/fathom.toml
sudo cp packaging/fathom.service /etc/systemd/system/fathom.service
sudo systemctl daemon-reload
sudo systemctl enable --now fathom
```

Edit `/etc/fathom.toml` for the callsign, the audio device, and the CAT link. `systemctl status fathom` follows the journal. CAT lines say `reconnecting` until the rig answers, then `CAT connected`.

### Who can change the radio

The HTTP API does not send `Access-Control-Allow-Origin`, so a page on another site cannot call it. The browser UI is served by Fathom itself and is same-origin. The Tauri window does not use this API for tuning; it calls the shell.

Bind `127.0.0.1` and nothing off the machine can connect. Bind `0.0.0.0` (as the sample config does) and a mutating request from another host must send the token from `api_token` or `--api-token`, in the `x-api-token` header or `Authorization: Bearer`. A client on the Pi itself, including `curl` to `127.0.0.1`, does not need the token. In a browser on another machine, set `localStorage.fathom.apiToken` to that value before a click-to-tune. `GET` routes, including `/api/health` and `/ws`, stay open so the waterfall still loads.

## Decode one file from the shell

```bash
fathom generate demo.wav
fathom decode demo.wav --dial-khz 7000 --call N0CALL
```

## Decoder bench

Synthetic passbands and cached W1AW practice tapes. The numbers are in `bench/decoder.md`. SNR in the synthetic table is inside a 500 Hz bandwidth.

```bash
scripts/fetch-practice.sh
cargo run --release -p fathom-server -- bench
cargo run --release -p fathom-server -- bench --cpu
cargo run --release -p fathom-server -- bench --practice
```

`scripts/fetch-practice.sh` checks the files in `bench/practice/manifest.json` and stores them in `bench/cache`. That directory is gitignored. The manifest covers 5 through 40 WPM, Farnsworth at 15 WPM character speed through 15 WPM, and standard timing from 18 WPM up, plus one older 5 WPM tape and one older 20 WPM tape.

## What is still thin

- rtl_tcp watches the center 24 kHz of the dongle, not the full 240 kHz, so a busy band should be tuned so the signals you want sit near the center.
- Live microphone copy in the browser updates as audio arrives, from the input chosen in the Live menu. A file in Offline mode is decoded in overlapping 90 second slices so a long upload stays responsive, and the text is taken from the middle of each slice.
- SoapySDR is not linked yet. IQ from a file or from rtl_tcp already uses the complex decoder.

The decoder roadmap is in `docs/NEXT_STEPS.md`.
