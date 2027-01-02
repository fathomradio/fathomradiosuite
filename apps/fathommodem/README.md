<h1><img src="../../brand/modem.svg" alt="FathomModem" height="56"></h1>

[FathomModem roadmap](docs/roadmap.md)

FathomModem is a lean, open-source HF data modem and TNC transport, and a one-to-many broadcast file transfer program, written in Rust.

Connected sessions use selective-repeat ARQ and soft-combining HARQ. In broadcast mode, a fountain code lets many receivers collect one file from any packets they hear, without asking the sender for a missing block. The host interface listens on 127.0.0.1 unless the operator chooses another address: raw TCP command and data on 8300 and 8301, KISS on 8302, and a native JSON API, one object per line, on 8303. Keyboard-to-keyboard chat, HF email clients, and the shared waterfall UI live in [FathomDigital](https://github.com/fathomradio/fathomradiosuite/tree/main/apps/fathomdigital), which sits on this host interface.

## Goals

- An adaptive OFDM physical layer in three occupied bandwidths (about 500 Hz, 2300 Hz, and 2800 Hz) and a robust low-SNR profile. Pilots and channel estimation for fading, LDPC forward error correction, interleaving, PAPR control, and tolerance of frequency offset and drift.
- A link layer with selective-repeat ARQ and soft-combining HARQ, rate adaptation, a session handshake, and station identification sent in plain text.
- Broadcast file transfer with an in-house GF(256) fountain code. Payloads can be compressed with zstd. An optional ed25519 signature checks authenticity. Signing is not encryption.
- Interfaces: the host interface (raw TCP command and data on 8300 and 8301, KISS on 8302, a native JSON API on 8303) and a command-line tool. Keyboard-to-keyboard chat, HF email clients, and the shared waterfall UI live in [FathomDigital](https://github.com/fathomradio/fathomradiosuite/tree/main/apps/fathomdigital). CAT and PTT go through Hamlib and rigctld.
- The modem should run well on a Raspberry Pi 5. Core crates stay `no_std`-friendly where that is practical.
- A channel simulator (AWGN, the Watterson model at good, moderate, and poor severity, frequency drift, and QRM) and a bit-error-rate and throughput harness. Simulator tests never key a radio.

## Status

Early development. The workspace, license checks, and crate boundaries are in place. The OFDM physical layer has all four profiles: 2300 Hz, the robust low-SNR profile on the same carriers, 500 Hz (31 carriers 15.625 Hz apart, 484 Hz occupied) and 2800 Hz (87 carriers 31.25 Hz apart around 1625 Hz, 2719 Hz occupied).

- For automatic mode detection a station runs one receiver per set of carriers on the same audio, each on a thread of its own, and hears frames of every profile; `fathommodem sim --profile 500|2300|2800` picks the profile and `--detect-all` measures the cost of listening for all of them.
- `fathommodem-dsp` has filtering, resampling, and FFT helpers. `fathommodem-phy` builds and receives OFDM frames: 73 carriers 31.25 Hz apart around 1500 Hz (2281 Hz occupied), BPSK to 64-QAM, a preamble for detection, timing and frequency offset (up to 150 Hz), pilots for channel estimation and drift tracking, a convolutionally coded header, and PAPR control by clipping and filtering.
- The 2800 Hz profile also goes through a band-pass filter.
- The receiver finds strong carriers in the band, steady or keyed, and notches them out before demodulation, up to four at once; it corrects the OFDM carriers next to a notch for the notch's response and leaves out the few that the notch takes down.
- The robust profile uses the same carriers with a preamble twice as long, a header sent four times over eight symbols, and three increments of extra parity with every codeword, so its frames are found and decoded at about 6 dB lower SNR on fading channels; one receiver listens for both profiles.
- `fathommodem-fec` has LDPC codes at rates 1/2, 2/3, 3/4, and 5/6 in 768-, 1536-, and 2304-bit codewords, each extendable by up to three increments of extra parity (the robust profile sends all three with every codeword; the link layer does not yet send them on request for a codeword that failed), and an interleaver across codewords; the decode stage in `fathommodem-rt` spreads codewords over a pool of decoder threads.
- The simulator has AWGN, two-path fading, frequency offset and drift, QRM, and a bit-error-rate and throughput harness, run with `fathommodem sim`; `--fec` adds the LDPC code and `--interleave` the interleaver to the reference modem. The harness runs the receiver through the threaded pipeline in `fathommodem-rt`; `--cpu` prints CPU time per thread, `--pace` feeds audio in real time to check for capture overruns, and `--single-thread` runs everything on one thread.
- `fathommodem-broadcast` sends a file as a systematic random linear fountain code over GF(256), in blocks of up to 1024 symbols, zstd-compressed when that helps, with a metadata record (file name, sending station's callsign, type hint, optional ed25519 signature) repeated among the data packets so a station that tunes in late still gets it. A receiver recovers each block from any set of independent symbols about as large as the block, from any number of files at once; each packet rides in one LDPC codeword, and a codeword that fails to decode loses only its own packet. The broadcast stage in `fathommodem-rt` runs the block decoders on a pool of threads. `fathommodem sim --fec RATE --broadcast FILE` sends a file through the modem and the simulated channel and reports when it was recovered; `--sign` adds a signature made with a test key, and `--repair` sets the share of repair packets.
- `fathommodem-link` runs connected sessions that carry data both ways: a handshake that carries both callsigns as ASCII, one byte stream from each station to the other for the whole session, with the channel handed over when the other station has data waiting (at once when the holder has nothing left, or after a hold time when both have plenty), data bursts of up to eight frames acknowledged with a map of the codewords that decoded, soft combining of codewords sent again, a ladder of twelve data modes from robust BPSK at rate 1/8 to 64-QAM rate 5/6 chosen by the receiving station from the SNR and the codeword failures it sees, control messages on the robust profile (or, on a good link, in a shorter format on the 2300 Hz profile), and an identification message at least every ten minutes. `fathommodem sim --modem ofdm --session FILE` (or `--session-bytes N`) sends a file between two simulated stations over the channel model in both directions and reports how long it took; `--reply FILE` (or `--reply-bytes N`) has the called station send data back in the same session, and `--session-log` prints every over.
- `fathommodem-hostif` is the host interface: each station has a command port and a data port in the two-port layout used by existing HF mail clients, a KISS port, and a native API of one JSON object per line, meant for programs that exchange short messages, such as a game between two operators. A session stays up until either host ends it, and data written to either station's data port reaches the other one's, whichever station called. Besides sessions it sends datagrams: short unacknowledged messages for one station or for everyone, with a port number, each in one datagram frame sent twice.
- `fathommodem serve` serves a station on a radio (see [Radio](#radio)), and `fathommodem serve --sim` serves one or more stations (`--sim-station CALL`) on the channel simulator, both on 127.0.0.1 unless `--bind` says otherwise; `fathommodem tx-file` writes a broadcast to a WAV file and `fathommodem rx` receives broadcasts from one.
- `fathommodem-audio` records and plays through the sound card, and `fathommodem-rig` controls the radio and its push-to-talk through rigctld or the `fathom-stationd` transmit lease.

The on-air format is version 3 and is described, with test vectors, in [docs/on-air-format.md](docs/on-air-format.md). [docs/waveform.md](docs/waveform.md) describes the signal below it, so that others can write a receiver. A [draft of version 4](docs/on-air-format-v4.md) adds connected sessions that can be resumed. It is off by default and has been tested only in the simulator: `fathommodem sim --modem ofdm --session FILE --interrupt OVERS` breaks a session, restarts both stations and resumes it. Any change to it takes a new version number.

## Crate layout

Crates live under `crates/`.

| Crate | Role |
| --- | --- |
| `fathommodem-dsp` | Filtering, resampling, and other baseband helpers. |
| `fathommodem-fec` | Forward error correction and interleaving. |
| `fathommodem-phy` | OFDM physical layer: framing, pilots, channel estimation, synchronisation, PAPR control. |
| `fathommodem-link` | Sessions, ARQ with soft combining, rate adaptation, and station identification. |
| `fathommodem-broadcast` | Fountain-code broadcast file transfer. |
| `fathommodem-hostif` | TCP host interface, KISS, and the native API. |
| `fathommodem-sim` | Channel simulator and measurement harness. |
| `fathommodem-rt` | Threaded receive and transmit pipeline, with a single-thread mode, overrun accounting, and per-thread CPU reports; the radio's receive chain and transmit thread. |
| `fathommodem-audio` | Sound card capture and playback (ALSA, loaded at run time), and fake devices for tests. |
| `fathommodem-rig` | The shared `fathom-rig` rigctld client, a rigctld started for the operator, and push-to-talk with its safety rules, plus keying through the `fathom-stationd` transmit lease. |
| `fathommodem` | Command-line tool. `sim` runs the simulator, `serve` the host interface on a radio or the simulator, `tx-file` and `rx` write and read broadcasts as WAV files, `audio-devices` (or `devices`) lists sound cards, and `rig-status` shows the radio's frequency and mode. |

## Building

The shared code is in this repository too: see [how to change it](CONTRIBUTING.md#shared-foundation).

Install a stable Rust toolchain. `rust-toolchain.toml` selects stable, including rustfmt and clippy. No system libraries are required to build this tree on Linux. On macOS and Windows the sound card goes through the suite's shared `fathom-audio` (Core Audio, WASAPI), which needs nothing beyond the OS. At run time on Linux a radio needs ALSA (`libasound.so.2`, present on nearly every Linux system) and Hamlib's `rigctld` (the Hamlib utilities package of the OS).

```bash
cargo build -p fathommodem
../../scripts/check.sh fathommodem rust
```

The workspace includes a binary, so `Cargo.lock` is part of the tree.

## Manual

`fathommodem manual` lists the topics of this page and of the pages about the KISS port and the on-air format, which are part of the program. `fathommodem manual 5` prints one, and `fathommodem manual busy channel` finds the topics that have both words. No network is needed.

## Testing

Run the [pre-PR checks](CONTRIBUTING.md#testing) locally. Use [fictional calls](scripts/example-calls.txt) in fixtures. For changes to the modem or FEC, compare the simulator results below.

## Simulator

`fathommodem sim` sends random bits through a channel at a list of SNR points and prints the bit-error rate, frame-error rate, and throughput. `--modem ofdm` runs the OFDM modem; the default is a reference 100-baud two-tone FSK modem whose error rates have closed forms, which checks the channel and the SNR bookkeeping. The SNR is measured in 3000 Hz unless `--noise-bandwidth-hz` says otherwise. Throughput counts the whole air time, preamble and header included.

```bash
# Poor two-path fading (2 ms, 1 Hz), 20 Hz off frequency, a heterodyne 10 dB down
cargo run --release -- sim --channel poor --snr-db 0,5,10,15 --offset-hz 20 --qrm 2200:-10

# Moderate fading at the default SNR points, comma-separated output
cargo run --release -- sim --channel moderate --csv

# OFDM, 16-QAM with the rate 3/4 LDPC code, four codewords per frame
cargo run --release -- sim --modem ofdm --modulation 16qam --fec 3/4 --interleave 4 --channel moderate --snr-db 15,20,25
```

With `--modem ofdm`, `--modulation` takes `bpsk`, `qpsk`, `16qam` or `64qam`, `--interleave` sets the codewords per frame (default 4), and `--papr-clip-db` sets the clip level above the mean envelope power (default 6.5, or `none`). The receiver finds every frame on its own from the audio. `cargo run --release -p fathommodem-phy --example phy_cost` measures the transmitter's and receiver's CPU cost.

`--channel` takes `awgn`, `good` (0.5 ms, 0.1 Hz), `moderate` (1 ms, 0.5 Hz), or `poor` (2 ms, 1 Hz). `--delay-ms` and `--spread-hz` override the fading profile. `--qrm-keyed` adds a randomly keyed carrier. `--no-notch` turns off the OFDM receiver's notch filters, to compare. `--seed` fixes every random process, so runs repeat exactly. `cargo run --release -p fathommodem-sim --example channel_cost` measures the simulator's CPU cost.

## Radio

`fathommodem serve` without `--sim` serves one station on a radio: a sound card between the radio and the computer, and push-to-talk through Hamlib's rigctld or through `fathom-stationd`. It transmits only when given `--ptt`, and answers stations that call only with `--answer` or when a client turns that on. A client can turn it on just for as long as it is connected. Set `MY_CALL` to your station callsign before using the radio examples. Only `serve --sim` defaults to `N0CALL`.

```bash
# List sound cards and receive streams
fathommodem audio-devices

# Check the radio through a rigctld that is already running; nothing is keyed,
# and the PTT state is not asked for either
fathommodem rig-status --rigctld 127.0.0.1:4532

# A radio on a USB sound card, with FathomModem starting rigctld for Hamlib model 3073
fathommodem serve --call "$MY_CALL" --audio plughw:CARD=CODEC,DEV=0 \
    --ptt rigctld --rig-model 3073 --rig-device /dev/ttyUSB0

# The desktop's sound server, an existing rigctld, keyed with the data input selected
fathommodem serve --call "$MY_CALL" --audio default --ptt rigctld --rigctld 127.0.0.1:4532 --ptt-data

# A radio keyed by VOX
fathommodem serve --call "$MY_CALL" --audio default --ptt vox

# Hear through a receiver of its own, such as FathomSDR, and send through the radio
fathommodem serve --call "$MY_CALL" --audio-in "stream:Receiver one" --audio-out default --ptt station

# A radio owned by a running fathom-stationd, keyed through its transmit lease
fathommodem serve --call "$MY_CALL" --audio default --ptt station --station 127.0.0.1:7311
```

Sound cards are ALSA devices on Linux. `default` is the desktop's sound server: PipeWire on current systems, through its ALSA plugin, or PulseAudio; `pipewire`, `pulse` and `jack` name a server where its ALSA plugin is installed, and `plughw:CARD=...,DEV=...` reaches a card directly. `--audio-in` and `--audio-out` pick different devices for each direction. The card runs at `--audio-rate` (48000 Hz by default) and the modem converts to its own 8000 Hz. On macOS and Windows, `default` is the system's default device and other names are as `fathommodem audio-devices` lists them; the card runs at its own default rate and is mixed to mono. There, capture samples that do not fit the buffer are dropped, and each loss is logged with the count.

`--audio-in stream:NAME` hears a [receive stream](https://github.com/fathomradio/fathomradiosuite/blob/main/docs/receive-streams.md) that another Fathom program on this computer offers under that name, such as FathomSDR or `fathom-netaudio`. `fathommodem audio-devices` lists those that run. The stream has its own rate, and it cannot be sent to. When it ends, the modem waits for it to come back. A receiver of its own is heard later than the radio's sound card, so the station's own signal is left out 250 ms longer after each over. `--audio-in-delay-ms` changes that. If answers are missed, raise `--turnaround-ms` at both stations by the same amount.

While `fathom-stationd` runs, it owns the radio's CAT and push-to-talk. `--ptt station` keys through its transmit lease, which it grants to one program at a time and refuses in passive receive; the modem's own watchdog still applies. `--ptt rigctld` is refused while a station answers at `--station`, so two programs never key the same radio.

With `--rig-model`, FathomModem starts rigctld on 127.0.0.1 at the `--rigctld` port and stops it on exit; `--rig-device`, `--rig-baud`, `--rig-civaddr`, `--rig-ptt-type` and `--rig-ptt-device` (for keying with a serial line or a CM108 GPIO), and `--rig-conf` pass only what is given, so everything else keeps Hamlib's default for the radio.

Push-to-talk is made safe in several ways. The transmitter is unkeyed at start, when each over ends, on Ctrl-C or termination, and when the program panics. A watchdog unkeys it after `--max-tx-s` (45 s by default) whatever else happens, and the audio stops with it. Broadcasts and datagrams are planned to end about 2 s before that limit, so a lower limit means more, shorter overs. While it transmits, and for a moment after, the receiver hears silence, so it does not decode its own signal. A station sends only while it hears no other signal. When no audio at all arrives for a second, it sends nothing, because it cannot know whether the channel is free, and the log says so. `--ptt-lead-ms` and `--ptt-tail-ms` set the time from keying to the audio and from the audio to unkeying; `--turnaround-ms` (600 ms on a radio) the pause before answering. `--verbose` logs each over sent and heard. Capture overruns are logged; on Linux no audio is ever dropped.

To set the drive level, connect a dummy load and run `fathommodem two-tone` with the same `--audio`, `--ptt` and `--tx-level` as for `serve`. It keys the radio, sends 700 and 1900 Hz for 10 s (`--seconds`, at most 30) with peaks about as high as a data over's, and unkeys. Raise the level until the ALC just moves, then go back a little. It runs only when you start it, and Ctrl-C stops it. It does not send your callsign, so identify by voice or CW if you use it on the air. Stop `serve` first. The drive level matters for the width of your signal too: see [Width and where to use it](#width-and-where-to-use-it).

`cargo run --release -p fathommodem-rt --example radio_cost` measures the CPU cost of the audio path.

## Broadcasts from a running station

`serve --key FILE` signs every broadcast the station sends, from the command port and the native API. `FILE` holds the 32-byte seed of an ed25519 key, as for `tx-file --key`; make one with `head -c 32 /dev/urandom > station.key` and keep it private. Only the public key is ever shown or sent. A native client can send one file unsigned with `"sign": false`, or insist on a signature with `"sign": true`, which is refused when there is no key. Signing shows who sent a file and that it was not changed. It hides nothing.

To see who signed what you receive, list the keys you know in a text file, one public key and name on each line, and pass it to `serve` or `rx` with `--known-keys FILE`:

```text
# 64 hexadecimal digits, a space and a name
<public key> Net control
```

Get each key from its owner in person or by another route you trust. A station prints its own when it starts with `--key`. Received files are then marked as signed by a listed name, signed by a key not in your list, invalid, or unsigned. Native clients get `known_key` and `signer`. Every file is received either way, and the list is read when the program starts.

Broadcasts and datagrams use the 2300 Hz profile unless you choose another with `serve --broadcast-profile 500|2300|2800`. A native client can choose for one request with `"bandwidth_hz": 500`, `2300` or `2800`. Stations on a radio listen for all of them, so receivers need no setting. The 500 Hz profile puts the same power into a fifth of the bandwidth and takes about four times as long: a full robust frame lasts 26 s, so set `--format fast` or a higher `--max-tx-s` for larger files. The 2800 Hz profile needs a transmit filter at least that wide. Connected sessions always use 2300 Hz.

### Width and where to use it

The name of a profile is the room its carriers take. The signal is a little wider, as every signal with data on it is. This is what the audio measures, to the points 26 dB down:

| Profile | By total power | On a spectrum display |
|---|---|---|
| 500 | 600 Hz | 770 Hz |
| 2300 and robust | 2310 Hz | 2660 Hz |
| 2800 | 2690 Hz | 2780 Hz |

A test checks that no profile gets wider. The numbers are for the audio FathomModem makes, not for a radio. A radio driven into its ALC makes the signal much wider, so set the level with `two-tone` first.

- **The 500 Hz profile does not fit a limit of 500 Hz.** That matters where a band plan or the rules for automatic stations set one.
- **United States, HF:** data may be at most 2.8 kHz wide there, and a digital code of one's own must have a public description first ([97.307(f)](https://www.ecfr.gov/current/title-47/section-97.307), [97.309(a)(4)](https://www.ecfr.gov/current/title-47/section-97.309)). The one for FathomModem is published here ([format](docs/on-air-format.md), [waveform](docs/waveform.md)). The signal has not been tried on the air yet, so start with a dummy load.
- **United States, 6 m and 2 m:** the data segments allow unlisted codes and up to 20 kHz.
- **Answering without an operator:** `--answer` transmits by itself. With nobody at the controls, a US station on HF may do that only in the segments of [97.221(b)](https://www.ecfr.gov/current/title-47/section-97.221), or elsewhere with a signal of at most 500 Hz, which sessions are not.

Other countries have their own rules. These notes are not legal advice.

### Carrying on after a restart

`serve --save-broadcasts DIR` keeps what the station has heard of unfinished broadcasts in `DIR`, in one file for each station. The file is written at most every two seconds, so a crash loses little. Nothing is kept without the option.

After a restart the station does nothing with what it finds until a native client decides. `{"op":"saved"}` lists it, `{"op":"resume","transfer":ID}` carries on with one broadcast and `{"op":"discard","transfer":ID}` forgets it; without `transfer` they mean all of them. The packets are combined with those heard after the restart, and the file is reported only once it is whole and its checksum matches. A sender that changed the file starts a new broadcast with its own ID. A damaged file is renamed to end in `.damaged` and the station starts without it.

`DIR` holds parts of what others sent, unencrypted, like the broadcasts themselves.

`serve --save-sessions DIR` does the same for connected sessions, with a [draft of on-air version 4](docs/on-air-format-v4.md). It has been tested on the simulator only and is off without the option. Both stations need it on.

- A native client opens a session with `{"op":"connect","to":CALL,"resumable":true}`. The reply has its `session` ID. All other sessions stay on version 3.
- If the link breaks, or either program stops, `{"op":"saved"}` lists the session under `sessions`. `{"op":"resume","session":ID}` calls the other station and goes on, and `{"op":"discard","session":ID}` forgets it. Either station can call back. A station never calls by itself.
- Each station says how much it has, with a checksum. If they do not agree, `failed` gives the reason `cannot_resume`.
- Data goes compressed where that makes it smaller. Byte counts in events are always of the data itself.
- After `resumed`, a client gets only what it has not had yet. A client that lost data it was given should discard the session and start again.

The file holds what is still waiting to be sent, unencrypted. A station keeps up to 16 broken sessions and drops the oldest first.

## KISS

See [the KISS port](docs/kiss.md) for the frame types and the limits that matter to AX.25 programs.

## Receive level and busy channel

A native client that sends `{"op":"monitor","on":true}` is told when the station starts or stops hearing another signal (`busy` events). On a radio it also gets a `level` event each second with the peak and average of the received audio in dB below full scale and whether any sample clipped, to help set the radio's output level. Other clients see nothing new. Any meter belongs to the client.

The station starts no call, broadcast or message while another signal is on the frequency, and sends it once the frequency has been free for about three seconds. Morse, voice, carriers and most digital modes are noticed between 300 and 2700 Hz, Morse down to about 12 dB below the noise in 2500 Hz. Wide modes that sound like even noise, such as digital radio, are noticed by the pattern they repeat. A few wide modes repeat nothing and are missed, and so are weaker signals. So still listen before you send. A session that is under way goes on. `serve --send-over-others` turns this off, for a radio that makes a steady tone of its own. Of 298 recorded signals, this noticed 255 for most of the recording. Recorded band noise stayed free.

## License

The source is under the GNU General Public License, version 2 or later: [LICENSE](../../LICENSE). Built programs contain Apache-2.0 libraries and are distributed under version 3 or later. [NOTICE.md](../../NOTICE.md) has the copyright notice and the parts under other licenses.

New third-party dependencies must pass `cargo deny check`. The allow list is MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later. Hamlib is linked dynamically or used through rigctld.
