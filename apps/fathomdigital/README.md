<h1><img src="../../brand/digital.svg" alt="FathomDigital" height="56"></h1>

[FathomDigital roadmap](docs/roadmap.md)

FathomDigital is the digital-modes application in the Fathom amateur-radio suite. The desktop apps share window chrome, typography, colors and waterfall controls.

- [Fathom](https://github.com/fathomradio/fathomradiosuite) is the shared core.
- [FathomCW](https://github.com/fathomradio/fathomradiosuite/tree/main/apps/fathomcw) is the CW skimmer. Morse stays there; this catalog does not grow a second CW mode.
- [FathomDigital](https://github.com/fathomradio/fathomradiosuite/tree/main/apps/fathomdigital) is this app: the keyboard, weak-signal, image, Winlink, and utility terminal.
- [FathomModem](https://github.com/fathomradio/fathomradiosuite/tree/main/apps/fathommodem) is the open HF data modem.
- [FathomLogger](https://github.com/fathomradio/fathomradiosuite/tree/main/apps/fathomlogger) is the local-first logbook.

**Development status.** The CLI prints the version and mode catalog, monitors packet, decodes and sends live RTTY, PSK, FT8, FT4, JS8, WSPR, JT65, JT9 and JT4, decodes packet audio, and reads and writes RTTY, PSK, FT8, FT4, JS8, WSPR, JT65, JT9 and JT4 in WAV files. The desktop window shows the waterfall, decodes live FT8, FT4, JS8, WSPR, JT65, JT9, JT4, PSK, RTTY and packet, sends PSK, RTTY, FT8, FT4, JS8, WSPR, JT65, JT9 and JT4 text, shows APRS stations on a map, exchanges APRS messages through a KISS TNC, writes and exchanges Winlink messages, and moves files over FathomModem. It has not been tried with a radio. Keep it out of operator release bundles until then. Cargo publication of the catalog CLI is disabled. See the [mode roadmap](docs/modes-roadmap.md) for what comes next.

## Outside code

Implementation comes from published specifications, papers, and standards where they exist. Code from other projects may be reused with credit when its license allows that. [Contributing](CONTRIBUTING.md#outside-code) has the rules. `deny.toml` rejects every third-party crate whose license is outside this set: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

Closed waveforms are not reimplemented. VARA, PACTOR, CLOVER, and G-TOR are TCP bridges to a TNC the operator already runs. ARDOP, and the open modem that stands in for that class of HF data waveform, live in FathomModem. This app owns the session.

## Architecture

- **Crates** with a hard edge between audio, DSP, FEC, modes, rig control, and the UI session. See [docs/architecture.md](docs/architecture.md).
- **Lock-free SPSC rings** between the audio callback and the DSP thread. The callback does not allocate, lock, or decode.
- **A Rayon worker pool** for simultaneous decoders. One `ModeDecoder` per worker. FFT scratch is allocated when the plan is built, not per column.
- **A GPU waterfall contract** shared with the rest of the suite: WebGL2 baseline, optional WebGPU, a ring texture, a 256-entry palette, overlays drawn above the texture. See [docs/shared-ui-spec.md](docs/shared-ui-spec.md).
- **CAT, FathomModem, and external TNCs** as typed endpoints. Loopback is the default. PTT changes only when a caller asks.

## Workspace

```text
crates/fathomdigital-core     traits, registry, waterfall column
crates/fathomdigital-dsp      Hann, FFT, Goertzel, worker pool
crates/fathomdigital-fec      CRC-16/ISO-HDLC, K=7 rate-1/2 Viterbi
crates/fathomdigital-audio    SPSC ring and capture/playback policy
crates/fathomdigital-rig      CAT, FathomModem TCP ports, TNC bridge
crates/fathomdigital-files    file transfers over a running FathomModem
crates/fathomdigital-winlink  Winlink messages: format, session, ways to a gateway
crates/fathomdigital-modes    catalog, RTTY, PSK, packet audio, the channel probe, and receive-only KISS/AX.25/APRS
crates/fathomdigital-js8      what the frames of JS8 say, and the frames for a text
crates/fathomdigital-server   loopback session API
crates/fathomdigital-wasm     catalog and one waterfall column for the browser
crates/fathomdigital-cli      `version`, `modes`, `decode`, `encode`, `listen`, `send`, `devices`, `mail`, `macro`, `form`, `split`, `files`, `winlink` and the receive-only `packet` monitor
```

RTTY at 45.45, 50 and 75 baud is the first on-air codec. AX.25 packet at 300 and 1200 baud is the second. PSK31 and QPSK31, with their faster forms up to 500 baud, are the third. The channel probe (`probe`) is an aligned 1 kHz tone used to test the traits. The probe is not an on-air mode and it is not in the catalog.

## Build and test

Use stable Rust. Linux also needs the ALSA headers, `libasound2-dev`. See [local verification](CONTRIBUTING.md#local-verification) for the pre-PR checks.

Inspect the catalog and server status locally.

```bash
cargo run -p fathomdigital-cli -- --help   # every command; the built program is ../../target/debug/fathomdigital
cargo run -p fathomdigital-cli -- modes
cargo run -p fathomdigital-server -- status
```

Open the desktop window. Open **Settings**, then **Audio**, and choose **Test signals** as the source, to try it without a radio.

```bash
npm ci && npm run build
cd src-tauri && cargo run
```

### Linux packages

```bash
npm ci
cd src-tauri && npx @tauri-apps/cli@2 build --bundles deb,rpm
```

This writes a `.deb` and an `.rpm` for the computer it runs on to `../../target/release/bundle/`. Build on the oldest system that should be able to use them. They are not signed. Installing one, for example with `sudo apt install ./Fathom\ Digital_0.1.0_amd64.deb`, adds the app to the menu. It starts nothing and opens no port.

Whoever gets a package must be able to get its source. Commit, then run `../../scripts/source.sh OUT_DIR` and put the archive that it writes beside the packages. It holds this repository, the shared code and every Rust library, 70 MB or so. A release published on GitHub gets it by itself. The `licenses` folder of an installed package has the license texts.

The `.rpm` needs OpenSSL 3, which Fedora 45 and openSUSE Tumbleweed install with it. Packages built on Ubuntu 24.04 open their window on both. Arch Linux has no package: with `webkit2gtk-4.1`, `alsa-lib`, `openssl-3` and `gst-plugins-base` installed, the program from the `.deb` runs there.

### RTTY

`decode` prints the text in a WAV file of any common sample rate. `encode` writes one, and never replaces a file. Neither opens a device or a radio.

```bash
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/rtty-45.wav
```

```text
CQ CQ DE N0CALL N0CALL FN31 K
```

The defaults are `--mode rtty-45`, a 170 Hz `--shift` and tones around `--center` 2210 Hz with mark on the lower one, which suits lower sideband. Add `--reverse` for a recording made on upper sideband.

With `--find`, no settings are needed. It reads every RTTY signal in the audio at once and prints what it worked out about each. It knows 45.45, 50 and 75 baud and shifts of 170, 425 and 850 Hz.

```bash
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/rtty-50.wav --find
```

```text
1	found	rtty-50, 170 Hz shift, mark 2117 Hz, space 2287 Hz
1	cq	CQ CQ DE N0CALL N0CALL FN31 K
```

A line that calls CQ starts with `cq`, and any other with `text`. The tones it reports are within about 10 Hz.

### PSK31 and QPSK31

`decode`, `encode`, `listen` and `send` take `--mode psk31`, `psk63`, `psk125`, `psk250` or `psk500`, and the same names with a `q` in front for QPSK. `--center` is the carrier's audio frequency, 1000 Hz unless you say otherwise. Tune to within about 5 Hz for PSK31 and 2 Hz for QPSK31. The decoder then follows the signal.

```bash
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/psk31.wav --mode psk31
```

```text
CQ CQ de N0CALL N0CALL FN31 pse k
```

BPSK reads the same on either sideband. QPSK does not: use upper sideband, or add `--reverse` on lower. `--shift` is for RTTY only.

`--find psk` reads every PSK signal in the audio at once, up to 32 of them, and prints the mode, the carrier and the signal's level against the noise in 2500 Hz. `--find` alone looks for RTTY.

```bash
cargo run -p fathomdigital-cli -- listen --find psk
```

```text
1	found	psk31, 1412 Hz, -4 dB
2	found	qpsk63, 1890 Hz, 7 dB
1	cq	CQ CQ de N0CALL N0CALL FN31 pse k
```

A signal needs a few seconds of text before it is believed, and its first words are kept. A much stronger signal close by can cost a weak one its first word. To read just one of them, give its mode and carrier to `--mode` and `--center`.

### NAVTEX and SITOR-B

`decode` and `listen` take `--mode navtex` and `--mode sitor-b`. Both are written from ITU-R Recommendations M.476-5, M.540-2 and M.625-4. These are safety broadcasts, so FathomDigital only receives them. No command and no part of the window sends them.

```sh
cargo run -p fathomdigital-cli -- listen --mode navtex --messages navtex-log
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/sitor-b.wav --mode navtex
```

```text
XA07 | station X | subject A (navigational warning) | number 07 | complete
TEST MESSAGE. LIGHT BUOY 4 UNLIT IN 41-30.5N 072-10.0W.
NO REAL WARNING.
```

Use upper sideband with the dial 1.7 kHz below the station, for example 516.3 kHz for 518 kHz. `--center` changes the audio place, and `--reverse` is for lower sideband. A lost character is printed as `*`. A message whose start or end was missed is shown and marked `incomplete`. A message is marked `repeat`, and its text left out, only when a clean copy that says the same came in the last 72 hours. Number 00 is always shown. `--messages FOLDER` keeps each message in a file of its own, in a folder that exists. In the desktop window, choose NAVTEX or SITOR-B under **Mode**. While the radio is followed, each message shows the frequency it began on, for an upper sideband dial, or a lower one with **Reverse the tones** on.

**Do not rely on this for safety at sea.** It is not an approved receiver.

### Slow-scan pictures

`decode` and `listen` take `--mode sstv`. It is written from the mode specifications that JL Barber, N7CXI, presented at Dayton in 2000 and from the tables in Image Communication on Short Waves by Martin Bruchanov, OK2MNM. It reads Martin 1 and 2, Scottie 1, 2 and DX, Robot 12, 24, 36 and 72, PD 50 to 290, Pasokon P3, P5 and P7, SC2-60, 120 and 180, the MP, MR and ML modes of MMSSTV, and in shades of gray Robot B&W 8 and 12 and FAX480. The mode is found by itself, up to 1 kHz off, and also when the start of the picture was missed. Only the three Robot modes of 8 and 12 seconds need their start. `--pictures` names a folder for PNG files. No picture is written over another.

```bash
cargo run -p fathomdigital-cli -- listen --mode sstv --pictures pictures
cargo run -p fathomdigital-cli -- picture test.wav --mode robot-36
```

`picture` makes a WAV file of a test picture, or of a PNG named after it. It opens no radio. The desktop window [sends pictures](#slow-scan-pictures), as described below.

In the window, choose **SSTV**. A picture is painted as it comes, and the newest twelve are kept. Lightness, contrast, sharpness, specks and inversion change only what is shown, saved and copied. The picture that came stays as it was, and **Undo** takes back one change at a time.

Turn on **Save received pictures and charts automatically** in Settings, under **Audio**, to have each one written to a folder of your choice when it is over, as it came and named with its time. No file is written over. Test signals are left out. **Show in folder** beside the word that something was saved opens the folder with the file marked.

**Log contact…** opens a contact in FathomLogger with the picture's own time and the frequency the radio was on. You check and save it there. It needs a Fathom Station with FathomLogger connected.

**Send a picture** opens cards for a CQ, a reply, a report and a 73. A card has a color or an image behind it, and text, images and the newest received picture on it. Fields such as `{call}` and `{report}` are filled in, and empty ones are left out. **Look up** asks FathomLogger for the name, place and grid of the call and fills in what is still empty. FathomLogger looks in your log and at the lookup services that you turned on there. **Preview weak signal** shows how the picture comes out of a weak signal, without sending. **Transmit picture** keys the radio once, for this one picture, and **Stop transmitting** or Escape ends it at once. **Tune carrier** sends 1900 Hz for less than 30 seconds. **Save all…** writes the cards with their images to a file, and **Add from a file…** takes them in on another computer. Your callsign and the contact are not in the file, unless you wrote them on a card.

Nothing repeats and nothing sends by itself. Most formats take longer than the 60 seconds that a transmission may last at first, so raise **Time limit** in Settings, under **Radio**. A station also has a limit of its own, usually 120 seconds, and refuses a longer picture before keying.

### Weather fax

`decode` and `listen` take `--mode wefax` for the weather charts that meteorological services send on HF. It is written from the WMO Manual on the Global Telecommunication System, No. 386, part III. A chart starts by itself at its start tone or its phasing lines, and ends at its stop tone. Tune in upper sideband 1.9 kHz below the published frequency.

```bash
cargo run -p fathomdigital-cli -- listen --mode wefax --charts charts
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/wefax.wav --mode wefax
```

`--start 120/576` begins at once, with the lines a minute and the index of cooperation, for a chart that is already being sent. The window has **Start now** for the same. It keeps the newest twelve charts, names the station by the published schedule when the radio is followed, and can move the left edge, take out a slant, cut off empty edges, for one chart or each new one, save, copy and print. The chart that came stays as it was, and the folder for received pictures gets it that way.

**Schedule** lists the charts of nine stations by time, from the list the United States National Weather Service published in March 2025. Choose charts and press **Start automatic tuning**: half a minute before each, the radio of this computer's station is tuned to the published frequency with the best chance. The chance is a rule of thumb from the distance and the sun, not a forecast. When nothing comes, the plan goes on with the next chart. It stops when you tune the radio, choose another mode or press **Stop automatic tuning**, and it never starts by itself.

### WWV and WWVH

`decode` and `listen` take `--mode wwv` for the time signals of NIST on 2.5, 5, 10, 15, 20 and 25 MHz. It is written from NIST Special Publication 250-67. Receive in AM, since the time code is a 100 Hz tone that a filter for speech takes away.

```bash
cargo run -p fathomdigital-cli -- listen --mode wwv
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/wwv.wav --mode wwv
```

It finds the ticks first, then the minute, and gives a time only when no other time explains the code nearly as well. That takes one to two minutes with a good signal. In the window, **Find the best frequency** tunes the station's radio to each frequency and stays on the strongest. The dial goes back when nothing is heard. The difference to this computer's clock can be used for FT8 and FT4. It includes the delay of the signal and of the sound card. FathomDigital never sets the computer's clock.

### FreeDV

`decode` and `listen` take `--mode freedv` for digital voice on HF: the second version of the RADE signal, 14 carriers from 1062 to 1875 Hz. A signal may be up to 25 Hz off. One that is about 62.5 Hz off is told, so that you can tune the radio.

```sh
cargo run -p fathomdigital-cli -- listen --mode freedv --speech speech
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/freedv.wav --mode freedv
cargo run -p fathomdigital-cli -- encode signal.wav speech.wav --mode freedv
```

```text
speech | 5.6 s | +18 dB | +0 Hz | end of over
```

With `--speech`, each over becomes a WAV file in that folder. In the window, choose **FreeDV** and then the sound output under **Play speech on**. Until you choose one it is silent, and it never plays on the output that feeds the radio. Noise makes the speech less clear instead of breaking it off. The first version of the signal and the older FreeDV modes are not read, and neither is a callsign sent beside the speech, since its format is not in the sources that this program may use.

To transmit, choose your **Microphone** in the window and press **Talk**. Press **End over** when you are done: the radio goes back to receive in about a second, after the signal that tells the other station so. Escape stops at once, and the time limit in Settings ends an over in good order. The microphone is open only while you talk, and no other app or paired device can open it. Say your callsign, as on any voice mode. `encode` makes the signal from a WAV file with speech, and sends nothing.

The waveform and the networks come from two projects under BSD licenses. [Their notice](crates/fathomdigital-modes/assets/freedv/NOTICE.txt) names them.

### DominoEX, THOR and MFSK

`decode`, `encode`, `listen` and `send` take `--mode dominoex-4`, `-5`, `-8`, `-11`, `-16` or `-22`, the same with `thor-`, and `mfsk4`, `mfsk8`, `mfsk11`, `mfsk16`, `mfsk22`, `mfsk31`, `mfsk32` or `mfsk64`. `--center` is halfway between the lowest and the highest tone, 1500 Hz unless you say otherwise. They are written from the authors' descriptions, which `docs/modes-roadmap.md` names.

```bash
cargo run -p fathomdigital-cli -- listen --mode dominoex-11
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/mfsk16.wav --mode mfsk16
```

`--find tones` reads every such signal between 250 and 3000 Hz at any speed, and says which mode it is. In the window, choose **Find DominoEX, THOR and MFSK**. A signal is shown once it has followed the rules of its mode for three seconds or more, and its first words are kept. Add `--reverse` for lower sideband. DominoEX and THOR have the same tones, so THOR that is too weak to read may be shown as DominoEX with wrong letters. MFSK64 is not looked for, and an Olivia 4/125 signal may be shown as MFSK32 with wrong letters.

With a mode of its own, a DominoEX or THOR signal is found up to 60 Hz from the chosen place, MFSK up to two tones. THOR and MFSK correct errors, so their text comes some seconds late: 3 s with MFSK16, 13 s with THOR 4. DominoEX has a second text for when nobody types. It is shown in brackets on a line of its own. The second text of THOR is not shown, since its alphabet is not described. While sending, FathomDigital has no second text.

### Olivia

```bash
cargo run -p fathomdigital-cli -- listen --mode olivia-8-250
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/olivia-32-1000.wav --mode olivia-32-1000
```

Olivia is slow and is read in much noise. The first number is how many tones it has and the second how wide it is, in Hz: `olivia-4-125`, `olivia-4-250`, `olivia-8-250`, `olivia-8-500`, `olivia-16-500`, `olivia-16-1000` and `olivia-32-1000`. Choose the size and the place: a signal is found up to two tones from it, and `--find` does not look for Olivia. Text comes in blocks of two to five characters, one every one or two seconds (every four in 4/125), and the first block a little later. Only plain letters, digits and signs can be sent.

In simulated noise, 8/250 reads down to about −15 dB and 32/1000 to about −14 dB, in 2500 Hz. Clean recordings that another program made in every one of these sizes read without an error.

### Contestia

```bash
cargo run -p fathomdigital-cli -- listen --mode contestia-8-250
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/contestia-32-1000.wav --mode contestia-32-1000
```

Contestia is Olivia at twice the speed. It needs a signal that is 1 to 2 dB stronger and has capital letters only, so what you type goes out in capitals. The sizes are those of Olivia, from `contestia-4-125` to `contestia-32-1000`, and a signal is found up to two tones from the chosen place.

It is written from the page "Contestia et RTTYM" by F1ULT, after Patrick Lindecker. In simulated noise, 8/250 reads down to about −14 dB and 32/1000 to about −13 dB, in 2500 Hz. Clean recordings that another program made in every one of these sizes read without an error. Whether other programs read ours is still to be seen.

### MT63

```bash
cargo run -p fathomdigital-cli -- listen --mode mt63-1000-long
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/mt63-500-short.wav --mode mt63-500-short
```

MT63 sends 64 carriers at once and spreads each character over all of them and over some seconds, so a burst of noise or a missing part of the band does little harm. The number is its width in Hz: 500, 1000 or 2000, at 5, 10 or 20 characters a second. `short` and `long` say how long a character is spread. Both stations need the same width and kind. By custom the lowest carrier is at 500 Hz, which is the usual place here too: `--center` is 750, 1000 or 1500 Hz unless you say otherwise. A signal is found up to four carriers from the chosen place, and `--find` does not look for MT63.

Text comes late: 3 s at 1000 Hz with `short` and 6 s with `long`, half of that at 2000 Hz and twice at 500 Hz. The carriers share the power, so keep the level low enough that the ALC does not move. Only plain letters, digits and signs can be sent.

In simulated noise the narrow kinds read down to about −10 dB in 2500 Hz, those of 1000 Hz to about −7 dB and those of 2000 Hz to about −4 dB. Clean recordings that another program made in all six kinds read.

### Hell

`decode`, `encode`, `listen` and `send` take `--mode hell`, with `--center` for the tone, 1000 Hz unless you say otherwise. It is written from "Hellschreiber Modes - Technical Specifications" (Murray Greenman, 1998).

```bash
cargo run -p fathomdigital-cli -- listen --mode hell
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/hell.wav --mode hell
```

Feld-Hell sends pictures of letters, and you read them by eye. FathomDigital does not turn them into text, so there are no marked calls. Each line is shown twice, one above the other, so that one of the two is whole. In the window, choose **Feld-Hell** and click the signal on the waterfall. **Save…** writes what came as one picture.

You can send A to Z, digits, spaces and `. , ? ! / + - = : ( ) ' " @`, at 2.5 characters a second. The letters were drawn for this project. The usual frequencies are not in the document, so none are listed. Add your own under **Frequency**.

The same document describes two kinds with a tone for each row of the letters. They hold up better against clicks and lightning, and each line is shown once.

- `hell-smt`, **S/MT-Hell** in the window, sends one tone at a time: five rows 30 Hz apart, 30 dots a second, about 1.7 characters a second. The letters lean to the right. The transmitter need not be linear.
- `hell-cmt`, **C/MT-Hell**, sends up to nine tones at once, 20 Hz apart, at 2 characters a second. The letters stand upright and look best, but the tones share the power, so it does not reach as far. The transmitter has to be linear: keep the level low enough that the ALC does not move.

Other speeds and spacings are in use and show here too, as wider, narrower, higher or lower letters. By custom these two are sent on LSB, with the lowest audio tone at the bottom. Letters on their heads come from the other sideband.

### FUNcube telemetry

`decode` and `listen` take `--mode funcube`, for the 1200 bit/s BPSK telemetry of the FUNcube satellites. It is written from "FUNcube-1 Downlink Data", issue 1.0, and Phil Karn's "Proposed Coded AO-40 Telemetry Format", which describes the error correction. FathomDigital only receives it.

```sh
cargo run -p fathomdigital-cli -- listen --mode funcube
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/funcube.wav --mode funcube
```

Set the radio to USB, so that the signal is in the middle of the passband. Its centre may be anywhere from 1000 to 2250 Hz and drift by up to 100 Hz a second. A frame comes every five seconds: the values of now, and a part of the whole orbit data, the high resolution data or a message. When all twelve parts of the whole orbit data were heard in a row, they are shown as one table. The document gives no units or scales, so values are shown as they are sent. A satellite with the extended protocol is shown as bytes.

### AX.100 satellite telemetry

`decode` and `listen` take `--mode ax100`, for satellites with a GomSpace AX.100 radio in its framing mode 5 ("ASM+Golay"). It listens at 1200, 2400, 4800 and 9600 baud at the same time. FathomDigital only receives it.

```sh
cargo run -p fathomdigital-cli -- listen --mode ax100
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/ax100.wav --mode ax100
```

Set the radio to FM and use its data or discriminator output, as for 9600 baud packet. For 9600 baud the sound card has to run at 22050 samples a second or more. Every frame is shown as bytes, with the characters that can be read beside them. What the bytes mean differs from satellite to satellite, so nothing more is said about them. **checksum right** means that the frame also ends in a CRC-32C that fits.

In framing mode 6 the same radio sends AX.25, which the packet modes read at the same speeds.

### Digital pictures (HamDRM)

`decode` and `listen` take `--mode hamdrm`. Such a signal carries a file, mostly a picture, and a whole file is the same to the last byte. It is written from ETSI ES 201 980 and from the parts of QSSTV that are under the GPL, version 2 or later. All three robustness modes are found by themselves, up to 250 Hz off tune. A file whose name ends in `.rs1` to `.rs4` has parts to spare, and is whole before every part has come.

```sh
cargo run -p fathomdigital-cli -- listen --mode hamdrm --pictures FOLDER
cargo run -p fathomdigital-cli -- picture out.wav --mode hamdrm --call N0CALL picture.jpg
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/hamdrm.wav --mode hamdrm
```

In the desktop window, choose **HamDRM (digital)** under Pictures. It shows who sends, how strong the signal is and how many parts of the file have come. A whole picture goes to the gallery with the slow-scan pictures, JPEG 2000 too, and a text file is shown. **Send a picture** makes a card as for SSTV and says how long it takes. A smaller picture, lower quality or a higher speed make it shorter. Spare parts make it longer, and the picture is still whole when some of it is lost. Each press sends one picture.

On the command line files go to FOLDER as they came. Many of them are JPEG 2000 (`.jp2`), which not every viewer opens. A file that is no picture and no text gets the ending `.bin`. `picture` only writes a WAV file. Keep the picture small: 10 kB take about a minute in the usual form. Not built: asking a station for missing parts, and answering such a request.

### HADES satellite telemetry

`decode` and `listen` take `--mode hades`, for the satellites of AMSAT-EA: HADES-SA, HADES-L and UNNE-1B, and MARIA-G, HADES-R and HADES-ICM of the same family. It is written from the descriptions of transmissions that [AMSAT-EA](https://www.amsat-ea.org/proyectos/) publishes, and listens at 200, 400, 800 and 1600 baud at the same time. FathomDigital only receives it.

```sh
cargo run -p fathomdigital-cli -- listen --mode hades --pictures FOLDER
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/hades.wav --mode hades
```

Set the radio to narrow FM and use its data or discriminator output. The signal is less than 4 kHz wide, so a narrow filter hears a weak satellite better. Voltages, currents, temperatures, counters, messages and the last 90 minutes are shown with their units. The parts of a picture of HADES-SA are put together, and `--pictures` writes it as a JPEG file. Speech (Codec 2) is named and not played.

### Mode IDs (RSID)

Some programs send 1.4 seconds of tones before a message that name its mode and place. Whatever mode is chosen, the window looks for these IDs between about 200 and 3800 Hz and adds a line for each. **Decode this** on the line changes to that mode and audio frequency and decodes the last minute again from the end of the ID, so the start of the message is not lost. A mode that FathomDigital does not read is only named.

To send the ID of your own mode, turn on **Send a mode ID (RSID) before each message** in Settings, under **Radio**. It is off at first, and modes without an ID are sent as usual.

```sh
cargo run -p fathomdigital-cli -- listen --mode rsid
cargo run -p fathomdigital-cli -- encode named.wav "DE N0CALL" --mode olivia-8-250 --rsid
```

It is written from "Technical aspects of RS ID and Call ID and use" by Patrick Lindecker, F6CTE (2010), and has the numbers of that list. Newer ones are not shown. The description leaves out one detail of the code, which was worked out from a recording of a real ID. In simulated noise, IDs read down to about −14 dB in 2500 Hz, and two hours of noise gave none.

### ALE 2G

`decode` and `listen` take `--mode ale-2g`, for the calls with which HF stations find each other. It is written from two reports for the US National Telecommunications and Information Administration: Report 96-327 and the HF ALE Simulator report of 1991. FathomDigital only receives them.

```sh
cargo run -p fathomdigital-cli -- listen --mode ale-2g
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/ale-2g.wav --mode ale-2g
```

```text
TO K1ABC | THIS IS N0CALL
TO N0CALL | THIS IS K1ABC
TO K1ABC | THIS IS N0CALL | Link quality: SINAD 21, errors 5, multipath 7 (codes), asks for a report | TEST ONLY. N0CALL DE K1ABC/7: 73?
THIS WAS K1ABD
```

Use upper sideband with the dial on the channel. The tones lie from 750 to 2500 Hz, and a dial that is 30 Hz off does no harm. `THIS IS` expects an answer, and `THIS WAS` ends the call. A line without `TO` is a sounding. A lost part of a name or message is printed as `*`. Long data messages and other commands are named and not read.

### POCSAG

`decode` and `listen` take `--mode pocsag`, for amateur paging and other networks that you may receive. It is written from ITU-R Recommendation M.584-2. The speed, 512, 1200 or 2400 baud, and the polarity are found without a setting. FathomDigital only receives pages, and it keeps none.

```sh
cargo run -p fathomdigital-cli -- listen --mode pocsag
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/pocsag.wav --mode pocsag
```

```text
1234567 | function 3 | 1200 baud | TEST ONLY. N0CALL DE K1ABC: a message that is longer than one batch, to see that it goes on past the synchronization codeword in the middle of it. 73
1000 | function 0 | 1200 baud | 0123456789-U[5]
2097142 | function 1 | 1200 baud | no message
5 | function 2 | 1200 baud | K1ABD
```

Take the audio from the FM receiver's data or discriminator output. A speaker output usually cuts the low frequencies that the bits need. Function 0 is read as digits and the others as text. `--as numeric` or `--as text` is for a network that does otherwise. A lost character is printed as `*`.

Pages are often private, and in many places the law forbids receiving or passing on those that are meant for others.

### FT8 and FT4

`decode`, `listen` and `encode` take `--mode ft8` and `--mode ft4`. Both are written from the authors' article in QEX, July/August 2020, and the tables they placed in the public domain.

```bash
cargo run -p fathomdigital-cli -- listen --mode ft8
cargo run -p fathomdigital-cli -- decode crates/fathomdigital-modes/tests/vectors/ft8.wav --mode ft8
```

Each message is one line: the start of its period in UTC, strength in 2500 Hz, how much later than usual it started, its lowest tone, and the text.

```text
14:03:15	-12 dB	+0.1 s	1500 Hz	CQ K1ABC FN31
```

`listen` needs this computer's clock to be right within half a second. If most messages show a second or more, set the clock. A WAV file has to start with a period, and its times count from 00:00:00.

`send` puts one message in one period, and ends:

```bash
cargo run -p fathomdigital-cli -- send "K1ABC K1ABD -07" --mode ft8 --turn odd --output "USB Audio"
```

`--turn even` is the first of each pair of periods, counted from the start of a minute, `odd` is the second, and `next` is whichever comes first. The radio is keyed just before the signal starts. A period that has begun can still be joined for 2.5 seconds in FT8 and 1 second in FT4.

A contact needs an operator. The program writes the usual answer when you click a message, and picks the periods in which the other station listens. Without more, each press of Transmit sends one message.

**One press per contact**, beside the contest, carries an FT8 or FT4 contact through in the desktop window. Click the message of a station, or press Transmit, and the usual messages go to that one station until the contact is complete. It ends when the station does not answer 5 times, works another one, or needs more than 12 messages. With **Repeat CQ**, Transmit repeats your CQ, at most 20 times, until stations answer. It then stops and waits for you to click the one you want, and goes on with the CQ after that contact. A complete contact opens in FathomLogger when the radio's frequency is known.

Both are off at each start. Escape, **Stop**, another mode, contest, sound source or frequency, a closed window, a failed transmission and a receiver that reads nothing end them at once. It never picks or answers a station that you did not click. Stay at the radio. WSPR, JT65, JT9, JT4 and JS8 keep to one press for each message.

The answer to a contest call uses the form of the contest: the grid after `CQ TEST` or `CQ WW`, `2A CT` after `CQ FD`, and a report with a state or a number after `CQ RU`. Set your exchange under **Edit messages…**. Choose a contest beside the periods to call CQ in it yourself. **European VHF** sends both grids, and then a report with your serial number and all six characters of your grid. With **Use FathomLogger's exchange** the number comes from the logger and counts up, and a station keeps the one it got. Your own number does not count up by itself. When an expedition answers two stations in one message, the second gets the usual answer. Sending several signals at once is not possible.

**Log contact…** opens the contact in FathomLogger, for you to check and save there. For FT8 and FT4 it takes the exchange from the messages of the two stations in the last ten minutes, and leaves empty what was not received. In RTTY and PSK, click a call and then the exchange in the received text, or type them. While the logger is in a contest, each click also goes to its entry line. While the logger is in a contest, a button offers its exchange when yours is another one. **Use FathomLogger's exchange** takes it for every message with `{myexchange}`, so a serial number counts up with each contact you log. It is off until you press it. In FT8 and FT4 it counts in Field Day, a roundup and European VHF. A station gets the same number again until you press **New contact**. A warning shows when the contest does not count the chosen mode, as Winter Field Day does with FT8 and FT4. Nothing is logged or sent by itself.

At the place you chose, weak messages for you are also tried with your callsign, the station you are answering and the usual closing words taken as known. A message that is sent again is added to the one before.

In the desktop window, choose FT8 or FT4 under **Mode**. Messages are listed period by period, and the last period's are marked on the waterfall. Click the waterfall to choose where you send. Your callsign and grid come from **Settings**, under **Station**, where one button takes over those kept on the Station page. FT8 is read twice: strong messages show about two seconds before the period ends, and the rest follows below them. Once everything is read, the window looks closer within 25 Hz of the place you chose, whatever the search is set to. Letters after a message tell how it was read, and pointing at them explains them: **E** told early, **S** read after stronger signals were taken out, **F** found only by the closer look, **C** read by adding an earlier period with the same message, **K** read with what is known of the contact, **G** the least certain bits were tried out. With **FT8 and FT4 search** on normal or deep, C and K also work away from that place: any weak message that is sent again, and one that is for you. Compare a message marked K or G with what you expect before you trust it. Text of older periods is dimmed, and the last two stand out. The window warns when signals start late or early enough to suggest a wrong clock.

When you cannot set the clock, press **adjust to the signals** in that warning, or move the periods with the arrows beside the period bar. This counts for receiving and for the period you send in. It does not change the system clock, and it ends when the receiver is retuned or the window closes. Under the bar, a line says whether the place you send at was clear in the last even and odd periods.

Turn on **Share decoded stations with FathomLogger and the map** in Settings to see them in FathomLogger's lists, map and alerts. They go to the station on this computer with the radio's frequency. Frequencies are left out when the radio does not answer or was tuned during the period. Test signals and recordings are never given.

In PSK and RTTY a station is given when it sends its own call twice in a row, the same both times, in a CQ or after `DE` in an answer: `CQ CQ DE N0CALL N0CALL`. Its frequency is above the dial, or below it when the radio is in lower sideband. The same call is not given again within a minute. Other text stays in the window.

**Start recording…** writes what is received to a 16-bit WAV file, up to the longest time chosen in Settings. The file keeps the UTC time of its start, so **Open recording…** reads it again with the times it had, FT8 and FT4 periods included. Other mono or stereo WAV files play too, and their times count from 00:00. Sending is off while a file plays, and the live audio comes back at its end. The window warns when the disk has less room than the recording may take, and ends it with 100 MB left. POCSAG pages are never recorded.

**Recordings** in the top bar lists what every Fathom app recorded on this computer, such as a satellite pass. It finds by satellite, mode or date, and **Play** reads a WAV or Opus file. A recording made here joins that list with its time, frequency and mode when it is complete. The files stay where they are. **Remove from list** does not delete one.

A station whose message you answer, or that you log from the waterfall, is told to the other Fathom apps on this computer. **Highlight the station I select in another Fathom app**, in Settings, works the other way: its messages stand out, and its call goes into an empty contact. Nothing is sent. It is off at first and needs **Use the radio of the station on this computer** under **Frequency** and a `fathom-stationd` with API 1.43. Settings also offers the theme and units that are kept on the station panel.

**Recording** in Settings, under **Audio**, chooses between WAV and Opus. An hour in Opus takes about 30 MB in place of 345 MB at 48 000 samples a second. It leaves out some of the sound: in simulated noise FT8 and FT4 lose about 0.1 dB by it, and the test signals of the other modes were still read. Keep WAV for sounds you want to study. Opus takes 8, 12, 16, 24 or 48 thousand samples a second, and other rates need WAV. Both kinds play here and in other programs.

**Allow remote transmitting**, beside the text to send, takes the texts that another app of this computer's station asks for, such as FathomLogger's function keys or the page of a paired device that you allowed to send. A text that is meant for another mode than the window's is refused. In RTTY and PSK it begins on a line of its own. It is off at each start. While it is on, each text goes out once, in the mode, place and sound output of the window, with the same limits as your own. An FT8 or FT4 message waits for its period. A text is refused while another one is sent and where the window could not send either. It stops when the device is no longer heard, and Escape ends it here. Taking texts ends when the station is stopped or goes away, and when you choose another radio. Turn it on in one window only when you run several. It needs a `fathom-stationd` with API 1.39.

**Keep listening when I close the window**, in Settings under **Decoding**, is off at first. With it on, closing the window while the app listens only hides it. Decoding, sharing with the station and a recording go on, and nothing is sent: a message on the air stops, and the transfers and the mail let go of their modem or TNC until the window is back. Start the app again to bring the window back. It also comes back by itself when the sound device fails. To end the app, press **Stop listening** and then close it.

**Save…** above the decoded text writes what is shown to a text file, and the one beside a NAVTEX message writes only that message. Each mode remembers its place, the reversed setting and the waterfall levels.

**Lock** keeps clicks on the waterfall, and the place's arrows, from moving that place. The arrows move it by 1, 10 or 100 Hz. **Show only** beside a line of text shows only that signal while the others are still read.

Settings has the waterfall's speed (0.1× to 4×), its darkest level, how many decibels lie between dark and bright, soft edges, and lines that mark the UTC time every 10, 15, 30 or 60 seconds. At a slow speed each line keeps the strongest of those it stands for, so short signals still show. The time is this computer's, and a recording that plays has no time lines.

**Lowest frequency** leaves out the bottom of the waterfall, **Resolution** chooses between short signals and signals close together, and **Darken everything beside the selected signal** dims the rest. None of them changes what the decoders hear.

With the station's radio, **Show station events over the waterfall** under **Frequency** lists the newest changes at the station with their UTC times: apps, the transmitter, the radio, uploads and alerts. **After a problem** opens it only then, until the problem is over or you close it. It is off until you choose. Clicks beside its button go through to the waterfall.

With the station's radio the waterfall and the scope also mark the stations of FathomLogger's spot list. Green was heard by an app of your station, blue with a dashed line was only reported by others. A star is something new, a dot something needed, and a dupe is struck out. Point at one for its park, its age and who reported it. A click goes to that place as anywhere else, and a double-click opens the station in FathomLogger for review. The logger sends nothing in an unassisted entry. It needs a station with API 1.37 or later, and **Show FathomLogger spots on the waterfall and the band scope** in Settings switches them off.

Turn on **Show radio frequencies instead of audio frequencies** in Settings to read the scale in kHz on the air instead of the tones in the audio. It needs the station's radio under **Frequency**, in upper or lower sideband. In modes with one chosen place, right-click the waterfall for **Tune the radio so this signal is at your audio frequency**, which moves the dial and not the place. It is not offered while **Lock** is on or something is sent.

`--depth fast` suits a slow computer and misses some of the weakest signals. `deep` takes two to three times as long as `normal` and reads a little more of the weakest FT8. A call in `<brackets>` was sent as a short code. It reads `<...>` until the whole call has been heard.

A receiver that passes more than the usual 3 kHz can be read further up. `--up-to 9000` looks for signals up to 9 kHz above the dial. In the window, choose 6000 or 9000 Hz under **Highest frequency** in Settings, and the waterfall and the decoder both go that far. The audio must bring it: at 12000 samples a second it ends below 6 kHz. Looking up to 9 kHz takes about three times as long. You still send between 100 and 3900 Hz, so to answer a station further up, tune the radio to bring it to your place first.

### WSPR

`decode`, `listen` and `encode` take `--mode wspr`. A message is a call, a square and a power in dBm, and takes one period of two minutes that starts on an even minute.

```bash
cargo run -p fathomdigital-cli -- listen --mode wspr
cargo run -p fathomdigital-cli -- encode wspr.wav "K1ABC FN31 37" --mode wspr
```

Set the radio to upper sideband and one of the frequencies under **Frequency**, such as 14.0956 MHz. All signals from 1320 to 1680 Hz above the dial are read, and each message is a line like those of FT8 with its drift, which is how much the frequency rose from start to end. In the window, choose WSPR under **Mode**.

The window also shows how far each station is. Set your grid under Messages first. **Latest from each station** lists each call once for each band, with the last heard on top. It takes the band from the radio's dial, and shows a dash when the dial was not known or moved to another band during the period. The list stays for a day, on this computer only. Recordings are marked there and are not kept.

To send, press **My message**, choose the power you use and press **Transmit**. One press sends once, in the next period of two minutes that suits, and nothing repeats by itself. Another app or device cannot send WSPR through this one. It keys the radio for 111 s, so set **Time limit** in Settings, under **Radio**, to 2 minutes, and check that yours can send that long at the power you use. The place is 1400 to 1600 Hz.

A call with an addition, such as `PJ4/K1ABC` or `K1ABC/P`, leaves no room for the square: the message is `PJ4/K1ABC 37`. A square of six characters goes in a second message, `<PJ4/K1ABC> FN31AB 37`, which you type yourself. It carries only a number made from the call, so it names the call to those who heard it in full before, and shows `<...>` to others. The list of stations puts both messages together. On the command line:

```bash
cargo run -p fathomdigital-cli -- send "K1ABC FN31 37" --mode wspr --max-tx-s 120 --output default
```

WSPR is written from "The WSPR Coding Process" by Andy Talbot (2009) and the figures on the ARRL's page about WSPR. The messages for longer calls and squares follow facts in WSJT 9.7 by Joe Taylor (GPL version 2 or later) and weakmon by Robert Morris (MIT). Heard stations are not given to FathomLogger or uploaded. Two recordings from the air were read, with one station each.

### JS8

JS8 sends free text and short commands in periods, a few letters in each, and is read about as deep in the noise as FT8. `decode`, `listen`, `encode` and `send` take four speeds:

| `--mode` | Period | Width |
| --- | ---: | ---: |
| `js8-slow` | 30 s | 25 Hz |
| `js8-normal` | 15 s | 50 Hz |
| `js8-fast` | 10 s | 80 Hz |
| `js8-turbo` | 6 s | 160 Hz |

```bash
cargo run -p fathomdigital-cli -- listen --mode js8-normal
cargo run -p fathomdigital-cli -- send "N0CALL FN31: CQ CQ CQ" --mode js8-normal --output default
```

A text begins with your own call, a grid if you like, and a colon. After that comes a CQ, `HB` for a heartbeat, another call with a command such as `K1ABC SNR -12`, or anything you want to say. A long text takes several periods, one after the other, and is sent with one press of Send. The radio stays keyed from the first to the last, and **Time limit** or `--max-tx-s` limits how long that may be.

A received message is shown again after each period with all of it so far. `…` stands for what was not read, or is still to come. A station that was not heard from the start has no call, so its message begins with `…`.

In the window, choose one of the speeds under **Mode**. All stations have to use the same one to read each other. Click a message to start an answer: a report for a station that called, or both calls for you to go on from when the message was for you. The program never answers by itself, also not to commands such as `SNR?`, and it does not relay or keep messages for others. The messages are not given to the station.

JS8 is written from the description and tables in the [js8](https://github.com/ibelinp/js8) project by Pieter Ibelings, under the MIT License. A two-minute recording made with other software was read in full, and JS8Call and FathomDigital read each other at all four speeds. Nothing was tried on the air.

### JT65, JT9 and JT4

These send one short message in a minute and are read far below the noise. `decode`, `listen` and `encode` take `--mode jt65-a`, `jt9-a` or `jt4-a`. The letter is the spacing of the tones: JT65 has A to C, JT9 A to H and JT4 A to G. JT65A and JT9A are the ones for shortwave. The wider ones are for paths that spread a signal, such as by way of the moon.

```bash
cargo run -p fathomdigital-cli -- listen --mode jt65-a
cargo run -p fathomdigital-cli -- encode jt9.wav "CQ K1ABC FN31" --mode jt9-a
```

A message is two calls with a square or report, such as `K1ABC K1ABD -12`, or any text of up to 13 letters, digits and `+-./?`. All signals from 100 to 5000 Hz above the dial are read, each minute, and shown as a line like those of FT8. In the window, choose one of them under **Mode**. `(?)` at the end of a message stands for something that was sent and is not known here.

`send` and the window send one message in the next minute that suits, as with FT8. Click a message to write the usual answer, or **CQ** to start. Reports go from -01 to -30, and the answer to `R-12` is `RRR`. A message that is ready up to 5 s late is still sent, without its start. It keys the radio for 47 to 49 s, so check that yours can send that long at the power you use.

```bash
cargo run -p fathomdigital-cli -- send "CQ K1ABC FN31" --mode jt65-a --output default
```

Their messages are not given to the station. In JT65, `RO`, `RRR` and `73` alone are sent as shorthand, two tones in turn, and read about 3 dB weaker than other messages. They name no station, so compare the frequency with the one you are working. The shorthand of JT4 and the fast kinds of JT9 are not read, since no full description of them was found.

They are written from Joe Taylor's paper about JT65 and Andy Talbot's descriptions of JT9 and JT4. Our tones match every example printed there. Beyond those, recordings of JT65A from the air, with five stations at once, and of JT65B and JT9A to JT9H from another program were read. JT4 has only read our own signals.

### A scope of the band

**Show the band scope above the waterfall** under **Frequency** draws the I/Q of a receiver on this computer, such as FathomSDR started with `fathomsdr serve --as "20 m"` and its radio. Choose that name above the scope. The waterfall and the decoders do not need it.

- Choose the width, from 20 kHz around the radio's dial to all that the receiver hears.
- The places of the chosen mode, or of all modes, are shaded by the list under **Frequency**, which you can change. What is in no amateur band is dark. The bands are the widest of any region, so they are no license to send.
- The pointer shows the frequency, band, mode and level, and where a click would tune. On a shaded place that is the mode's own frequency. Elsewhere the signal comes to the chosen place of the waterfall. A click tunes only with the station's radio shown, and never while **Lock** is on or something is sent.
- It says when the receiver is overloaded. A receiver wider than about 330 kHz is looked at only part of the time, so a very short signal can be missed.

### When the input goes away

A sound device that is unplugged, or a receive stream that ends, does not stop listening. The window says that it waits, tries every two seconds, and goes on when the input is back. A recording ends when the input goes away and does not start again by itself. An input that cannot be opened when you press **Start listening** is a problem at once, so a wrong choice does not go unseen.

### Several windows at once

`fathomdigital-desktop --instance "40 m"` opens a second window beside the first, for another receiver or another band. The name has 1 to 24 letters, digits, spaces, `-` or `_`. Each name has its own settings, sound devices, pictures, mail and transfers, and the logger shows its messages under its own name. The station still gives the transmitter to one at a time.

Starting the same name again, or the usual window again, brings the one that runs to the front.

### Several panels in the window

**Show several panels at once**, in Settings under **Display**, is off at first. With it on, the waterfall, what is read and the band scope each have a heading. Pull the heading to another part of the window, or choose a place there: left, middle, right, bottom, floating or **Own window**, for another screen. The line to send stays under them.

A panel in its own window is still a part of Fathom Digital. Escape there stops sending too. It closes with the main window, and when listening goes on in the background it comes back with the main window. After a start, press **Open it** once, because a window may not open by itself.

### A picture of the window

**Ctrl+Shift+S** copies a picture of the window and asks where to save it. Nothing else on the screen is in it. It works on Linux; Windows and macOS follow.

### New versions

**Check for updates once a day**, in Settings under **System**, is off at first. With it on, the app asks fathomradio.com for the list of versions and says when a newer one is out. **Download** gets it and checks its signature, and **Install and restart** closes the app and opens the new version. It is refused while a message is being sent. This works for the Debian package and the AppImage, and is built but untried for the RPM package, Windows and macOS. Other copies open the page of the version. Older versions are listed for going back by hand. No version is published yet and the app has no public key, so for now it installs nothing: [what is missing](https://github.com/fathomradio/fathomradiosuite/blob/main/docs/updates.md).

### Help inside the app

**Help** in the window shows these parts of the manual, one for each mode and task, with a search over all of them. It opens again where you stopped reading, works without a network and always matches the version you run.

The support report, under **About and support**, says how the app is set and what went wrong. Calls, names, grids, addresses and files are left out. Read it, add what happened, and save or copy it: nothing is sent.

The app log below it shows what the window's program met since it started: when it began to receive, when a sound card or the radio went away and came back, and each problem it showed. **Copy** leaves out calls, grids, addresses and files, and **Open data folder** opens the folder with everything this copy of the app keeps. The log itself is `log/fathomdigital.log` there, 1 MB at most, with three older ones. It stays on this computer. Start the window with `FATHOM_LOG=debug` to write more, and to the console as well.

### Live text and sending

`listen` prints live text and takes the same options. It opens no radio, so it cannot transmit.

```bash
cargo run -p fathomdigital-cli -- listen
cargo run -p fathomdigital-cli -- listen --stream
```

The first uses the default sound input. Choose another with `--input` and a name from `devices`. The second reads the audio that `fathomsdr serve` offers on `127.0.0.1:7312` through the [receive stream contract](https://github.com/fathomradio/fathomradiosuite/blob/main/docs/receive-streams.md). A stream with a name is found by it: `--stream "40 m"`. Any address that is not loopback is refused.

`send` transmits one message and ends. It is the only command that keys a radio itself. `mail send` and `mail ack` ask a TNC to, and `files` asks a running FathomModem.

```bash
cargo run -p fathomdigital-cli -- send "CQ CQ DE N0CALL N0CALL K" --output default
```

- `fathom-stationd` keys the radio when it runs. If it refuses, nothing is sent. With no station, name a loopback `rigctld` with `--rigctld`, or nothing is keyed.
- Set the radio's frequency and mode first. `send` changes neither. The RTTY tones suit lower sideband. Add `--reverse` on upper sideband. QPSK is the other way round.
- `--output` takes a name from `devices`, `default`, or `none` to key without sound for a check.
- Ctrl-C unkeys at once. A watchdog unkeys two seconds after the planned end. `--max-tx-s` (60) refuses longer messages, and so does a station whose own limit is too short.

A macro is a saved message with fields to fill in: `{mycall}`, `{mygrid}`, `{myname}`, `{myexchange}`, `{call}`, `{grid}`, `{name}`, `{report}` and `{time}` (UTC).

```bash
cargo run -p fathomdigital-cli -- macro set mycall N0CALL
cargo run -p fathomdigital-cli -- macro save reply "{call} DE {mycall} UR {report} K"
cargo run -p fathomdigital-cli -- macro show reply --with call=N0CALL --with report=599
cargo run -p fathomdigital-cli -- send --macro reply --with call=N0CALL --with report=599 --output default
```

`show` only prints the text. A field without a value stops the message. Only your own call, grid and name are saved, so one contact's details never go to the next. A macro is sent only by a `send` command.

### Saving text

Add `--save FILE` to `listen` or `send` to keep the text in a file on this computer. It is off unless you ask. Text is added to the end of the file as it comes, with the time in UTC and `rx` or `tx` in front of each line. Both commands can use the same file at once. A transmission that was cut short is marked.

### Message form

`form` writes a general message in the layout of ICS form 213 as plain text, and reads one back. It sends nothing.

```bash
cargo run -p fathomdigital-cli -- form new --to "SHELTER MANAGER" --from "NET CONTROL" --subject COTS --message "SEND 20 COTS TO THE SCHOOL." --out cots.txt
cargo run -p fathomdigital-cli -- send --form cots.txt --output default
cargo run -p fathomdigital-cli -- form read cots.txt
```

The date and time are filled in as UTC. `--incident` and `--approved` can be left out. The text carries a count of the message's words, and `form read` warns when the count is wrong. `form read` also takes a file that `listen --save` made without `--find`. The form does not identify your station, so send your callsign as well.

In the desktop window, **ICS 213 form…** beside the message writes a form too. When one was received, the button says so, and **Received forms** shows its fields and message. It warns when the count of words is wrong or the end is missing. You can correct the text there, paste one that came another way, and save it.

### Split

```bash
cargo run -p fathomdigital-cli -- split 14.085
cargo run -p fathomdigital-cli -- split show
cargo run -p fathomdigital-cli -- split off
```

`split` asks `fathom-stationd` to transmit on one frequency, in MHz, and receive on the dial. It never keys the radio, and split stays on until it is turned off. It works on radios the station reaches through `rigctld`. Any other is refused. `show` gives what the station last set, so a change made on the radio's front panel is not seen.

### Packet monitor

`packet` reads KISS frames, or packet audio at 1200 or 300 baud, and prints the AX.25 header and APRS report of each: positions, Mic-E, objects, items, weather, telemetry, status and messages. At 300 baud the two tones may lie anywhere from 520 to 2610 Hz. It never writes to the TNC and opens no radio, so it cannot transmit, digipeat or gate. The fixture is built from fictional frames by `crates/fathomdigital-modes/tests/packet_fixture.rs`.

```bash
cargo run -p fathomdigital-cli -- packet crates/fathomdigital-modes/tests/data/aprs-sample.kiss
```

```text
N0CALL-9>APZ001,WIDE1-1,WIDE2-1 position 41.50000 -73.00000 FN31mm ±9 m symbol /> "mobile in FN31"
N0CALL-9>APZ001,WIDE1-1*,WIDE2-1 position 41.50000 -73.00000 FN31mm ±9 m symbol /> "mobile in FN31" (duplicate)
N0CALL-7>APZ001 position 41.50833 -73.00833 FN31lm ±926 m symbol /- at 171944z "home, two digits blanked"
N0CALL-3>APZ001,WIDE2-2 position 41.75000 -72.50000 FN31sr ±0.3 m symbol /> "compressed"
N0CALL-1>APZ001 status "monitoring the local net"
N0CALL-1>APZ001 message to N0CALL-9 "hello from the hill" (id 12)
N0CALL-9>APZ001 ack to N0CALL-1 for 12
N0CALL-5>TQ3T5P Mic-E En Route position 41.57500 -72.76250 FN31on ±9 m symbol /> 36 kn course 270 "mobile on the net"
port 0: unreadable frame: address field is incomplete
frames 8, duplicates 1, unreadable 1, dropped 0
```

Without a TNC, `packet` decodes the audio itself from a WAV file, a sound input or a receive stream. Add `--baud 300` for HF packet, which is found within 100 Hz of the usual 1600 and 1800 Hz tones.

`--baud 9600` and `--baud 19200` read the scrambled FSK of fast packet, and `--baud fsk-1200`, `fsk-2400`, `fsk-4800`, `bpsk-1200` and `bpsk-2400` what packet satellites send. Scrambled and plain signals are read alike. FSK needs the audio of the FM discriminator, often called the 9600 or data output, because the filters for speech take it away. 9600 baud needs a sound card at 48000 samples a second, and so does 19200. For BPSK, tune an SSB receiver so that the signal lies around 1500 Hz, or 1800 Hz at 2400 baud. In the window you can choose another place on the waterfall.

A satellite's Doppler shift moves 9600 baud FSK out of a narrow FM channel. With a receiver of your own choice of width, such as FathomSDR, take 13000 Hz, which is 6.5 kHz on each side: `145000000:13000:fm --rate 48000`. Then a signal up to 3 kHz off tune is read as well as one in the middle. At 10000 Hz it is lost there, but a weak signal exactly in the middle is read about 1 dB sooner.

When there is clear data at the chosen speed for a while and no packet can be read in it, the list says so. It may be telemetry of another kind, or too weak. This is told for the fast kinds, not for 300 and 1200 baud tones.

```bash
cargo run -p fathomdigital-cli -- packet crates/fathomdigital-modes/tests/vectors/packet-1200.wav
cargo run -p fathomdigital-cli -- packet --audio
cargo run -p fathomdigital-cli -- packet --audio --stream
```

Add `--detail` for a second line under each frame with the time in UTC, the modulation and speed, and every byte in hexadecimal. A recording does not say when it was made, and a TNC does not say what it received, so those lines leave that out.

In the window, **Raw frame** under a packet opens the same: the date and time in UTC, the kind and speed, the bytes, and the satellite when another app follows one that this mode reads. That is the satellite that was followed, not proof of who sent the frame. **Copy** takes all of it with you.

Against a KISS TNC on loopback, such as FathomModem's port, run `cargo run -p fathomdigital-cli -- packet --kiss 127.0.0.1:8302`. A non-loopback address is refused.

Add `--publish` to send each APRS position, including those of Mic-E, objects and items, to `fathom-stationd` (default `127.0.0.1:7311`) as a station API 1.3 `map_observation` on the `aprs` layer, for FathomMap. Each station is one map item, keyed by its source address, so a new beacon replaces the last. An object is labelled with the station that reported it. Duplicates, status reports, messages and objects that were taken down are not sent. With no station running, the monitor says so and carries on. Publishing goes to the station only; nothing is ever written to the TNC.

### Pictures in packets (SSDV)

Balloons and some satellites send pictures as SSDV: a small JPEG in packets that can each be read alone. In every packet mode, a picture shows above the packets from its first packet on and grows with each more. Under it are the callsign, the size, how many packets came and how many are missing before the last one. What is missing has the color before it. **Save…** keeps it as a JPEG file, **Copy** puts it on the clipboard and **Delete** takes it away. The last 20 stay until the window is closed.

```sh
cargo run -p fathomdigital-cli -- packet --audio --baud 9600 --pictures ~/Pictures
cargo run -p fathomdigital-cli -- ssdv frames.bin ~/Pictures
```

The second one reads packets that another program saved as bytes. Packets are read with or without their error correction, also when they lie in the information of an AX.25 frame. Those of the lunar orbiter DSLWP-B leave out their first bytes and are not read, and neither is the 8-bit RTTY that balloons use.

It is written from the "SSDV" guide of the UK High Altitude Society. What the guide leaves out was found in a packet and pictures that two radio amateurs published; [the source](crates/fathomdigital-modes/src/ssdv/mod.rs) names them. That one packet reads correctly. Whole pictures were only tried with made-up ones, and none was received by radio.

### Packet mail

**Frequency** in the desktop window lists where each mode is usually found, by band. You can add, change and remove entries, choose one to come first on each band, and go back to the usual ones. Turn on **Use the radio of the station on this computer** to see the dial and to tune by band, by step or by typing a frequency. It is off by default and needs `fathom-stationd` with a radio. After you change the mode, a button offers the frequency for it. Nothing tunes without a press, and tuning is refused while a message is being sent. When the station has several radios, a list lets you choose the one FathomDigital uses, for the dial and for sending. Another radio is never keyed in place of one that is not running, nor a `rigctld` of your own. The entries are places stations use by habit: check your license and band plan before you send.

**Power** beside a picture card, and under **Frequency** when the radio is shown, tells the radio's power in percent and how the station keys it. Type a percentage and press **Set** to change it. It stays until you change it again. The station refuses while anything is being sent or when it only receives, and a radio that does not tell its power shows none. How the radio is keyed is chosen on the station's panel.

On Linux, Settings has **Gain of the sound card** as well, when the card or sound server offers one. It changes the input for every program that listens to it. **Decoder gain** changes only what FathomDigital decodes.

A radio with two receivers, or with the sound of its second one on another input, can serve two modes. Under Settings, give a mode its own sound, choose the input, and turn on **This audio comes from the radio's second receiver (VFO B)**. In that mode the window shows and tunes the second dial, and what it shares carries that frequency. Nothing is sent in it, because the radio sends on its first dial. The station must read the second dial (`--second-vfo VFOB`). When it does not, the window says so and tunes nothing. To hear the left and the right channel of one sound card apart, use `fathom-netaudio channels` of the station.

Turn on **Change the mode when I tune the radio to a listed frequency** under **Frequency** to have the mode follow the dial. It waits until the dial has rested for a second. Where two modes share a frequency, and away from the list, the mode stays. The place in the audio, the radio's own mode and sending are not changed. It is off by default.

While FathomSatellite follows a pass, it says which mode reads the satellite, and a button above the waterfall offers that mode. Turn on **Switch to the satellite's mode while FathomSatellite tracks a pass** under **Frequency** to have it done for you: the mode changes when the satellite rises, listening starts, and both go back afterwards. A mode that you choose meanwhile stays. It waits while you send or play a recording, and it never sends anything. It is off by default and needs a `fathom-stationd` with API 1.22.

In the desktop window, choose a kind of packet under **Mode**, or turn on **Listen for messages** under **Mail** to hear with a KISS TNC. **Stations** shows who was heard on an offline map and in a list: range and bearing from your grid, track, speed, altitude, weather, telemetry, and who reported an object. A picture stands for most APRS symbols, and the card names who repeated the last report and the local time there. Click a grid square for its country, local time and stations. **Display** changes lines, colors, night and the projection, and **Overlay on map** lays these controls over the map and lets it show through. Stations heard in the last 24 hours are kept on this computer and are there again after a restart, but not those from recordings and test signals; **Clear** removes them. **Message** only opens a new message. Nothing here sends or asks anyone. Map coastlines are coarse, so look at the range and bearing when two places are close. With **Share decoded stations with FathomLogger and the map** on, positions also reach the suite's shared map.

`mail` keeps APRS messages in a local inbox and outbox. Queueing, listing and listening work offline and send nothing.

```bash
cargo run -p fathomdigital-cli -- mail queue N0CALL-7 "hello from the hill"
cargo run -p fathomdigital-cli -- mail list
cargo run -p fathomdigital-cli -- mail listen --call N0CALL-1
cargo run -p fathomdigital-cli -- mail send 1 --call N0CALL-1 --kiss 127.0.0.1:8302
cargo run -p fathomdigital-cli -- mail ack 1 --kiss 127.0.0.1:8302
```

- `send` and `ack` hand one frame to the KISS TNC you name on loopback, and the TNC transmits it. Nothing is sent again or acknowledged by itself. Run `send` again to repeat a message.
- An outgoing message is queued, sent, acknowledged, expired after ten minutes with no answer, or failed. If a command is killed while handing a message over, the list says it may have gone out.
- A message that is heard again stays one message in the inbox.
- There is no digipeater path unless you add `--path`, and nothing is forwarded to the internet.
- While `fathom-stationd` runs, the logger's **Activity** says that a message came, was handed over, was acknowledged, got no answer or could not be sent. It names the other station, never what the message says. The desktop window tells it always, `mail listen` and `mail send` while they run.
- Messages are kept in `fathomdigital/mail.json` in your user data folder. Choose another file with `--file`.

### Winlink messages

**Winlink** in the desktop window and `winlink` on the command line write and read Winlink messages, with attached files. They share one inbox and outbox. Writing, listing and reading work offline and send nothing. This has been tried with made-up gateways and simulated radios only, never with a Winlink server, an account or a radio.

```bash
cargo run -p fathomdigital-cli -- winlink write --call N0CALL --to K1ABC --subject "Net" --attach plan.txt "At seven."
cargo run -p fathomdigital-cli -- winlink list
cargo run -p fathomdigital-cli -- winlink connect packet K1ABC-10 --call N0CALL --password-file password.txt
cargo run -p fathomdigital-cli -- winlink show 2
cargo run -p fathomdigital-cli -- winlink save 2 1 received.txt
```

You need a callsign and a Winlink account. **Connect** makes one connection, sends every message in the outbox, fetches what waits for you, and hangs up. There are three ways to a gateway:

- **Internet.** Off until you tick **Allow Winlink over the internet**, or run `winlink internet on`. It then goes to the Winlink servers when you press **Connect**, and at no other time.
- **Packet TNC.** The TNC program makes the AX.25 connection and keys the radio. It needs the AGWPE interface, usually at `127.0.0.1:8000`, and has to run on this computer. Digipeaters are used only when you name them.
- **FathomModem.** The modem makes the session and keys the radio. The gateway has to use FathomModem as well.

Two stations can also exchange messages without Winlink, by radio. One presses **Wait for a call**, or runs `winlink wait`, and the other connects with **This station is not a gateway** ticked, or with `--peer`. Each gives the other only the messages that are addressed to that station alone. All others stay in the outbox. Nothing proves that a station has the callsign it gives.

- Nobody is answered unless you press **Wait for a call**. It answers one station, for up to an hour, and then ends. Closing the window ends it too.
- A packet TNC answers a call to your callsign by itself from that moment on. One on another channel of the TNC is cut off.
- FathomModem answers a call by itself while you wait, and stops when the waiting ends. Turn off receiving files under **Files**, or end `files listen`, before you wait for a Winlink call, because both would answer.

By radio, one press keys the radio many times until the session ends. **Stop** ends it. If you end the command line itself during a session through FathomModem, end the session in the modem too.

- The password proves who you are and is never sent itself. The window forgets it when it closes. The command line reads it from the first line of the file you name, so that it is not in the list of running programs.
- **Also fetch for**, or `--also`, names other callsigns of yours and tactical addresses. Their messages come in the same session. An address with a password needs it: the window asks for each, and the password file has lines such as `OCANN password` after the first. The gateway decides whether it gives the messages out.
- Winlink messages are not encrypted. By radio anyone can read them, and many licenses forbid hiding what is said.
- "At the gateway" means that a gateway took the message, not that somebody read it. When a session breaks off, a message that the gateway did not confirm waits for the next one. A message that is offered twice is kept once.
- A message and its files may be up to 999999 bytes after compression. Each gateway has its own, lower limit and may refuse more. By radio keep them small.
- **Position report** writes a message with the position that you type, for the public map. Nothing reads your position by itself.
- Attached files are saved only where you say, and never opened. Look at who sent a file before you open it.
- Messages are kept in `fathomdigital/winlink` in your user data folder. Choose another folder with `--dir`.

Release builds use thin LTO and one codegen unit. Tests compile at `opt-level = 2`, matching FathomCW.

## Docs

- [docs/architecture.md](docs/architecture.md) — crate graph, audio path, scheduler, waterfall, rig and modem
- [docs/files.md](docs/files.md) — sending and receiving files over FathomModem
- [docs/modes-roadmap.md](docs/modes-roadmap.md) — mode inventory, specifications, proprietary edges, phases, golden WAVs
- [docs/shared-ui-spec.md](docs/shared-ui-spec.md) — theme, type, window, waterfall, and the cross-suite parity rule
- [CONTRIBUTING.md](CONTRIBUTING.md) — contributor and agent rules

## License

The source is under the GNU General Public License, version 2 or later: [LICENSE](../../LICENSE). Built programs contain Apache-2.0 libraries and are distributed under version 3 or later. [NOTICE.md](../../NOTICE.md) has the copyright notice and the parts under other licenses.
