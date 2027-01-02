# Architecture

FathomDigital owns the digital-mode catalog, codec interfaces, operator sessions and waterfall data. See [suite boundaries](../CONTRIBUTING.md#suite-boundaries) for CW, modem transport and logging. Shared primitives belong in the [foundation](https://github.com/fathomradio/fathomradiosuite#the-apps).

The desktop shell is the same shape as FathomCW: a Tauri v2 window around a React UI, with a Rust core. See [desktop shell](#desktop-shell). The crates below are the core it links.

## Outside code

Codecs are written from published specifications, papers, and standards. Code from other projects follows the [rules for outside code](../CONTRIBUTING.md#outside-code). Run `cargo deny check` against the [license policy](../../../deny.toml).

Use [shared rig control](../crates/fathomdigital-rig/src/station.rs) for CAT. Hamlib stays dynamic or runs as a separate `rigctld` process.

Proprietary waveforms stop at `TncEndpoint`. The bytes on that socket are whatever the operator's TNC already speaks (KISS, AGWPE, or that TNC's own TCP API). This tree does not grow a second implementation of those waveforms.

## Crate graph

Direct dependencies on other Fathom crates, excluding development dependencies. See the [workspace manifest](../../../Cargo.toml).

```mermaid
flowchart TD
  shared_audio["fathom-audio"]
  shared_client["fathom-client"]
  shared_dsp["fathom-dsp"]
  shared_fec["fathom-fec"]
  shared_rig["fathom-rig"]
  shared_stream["fathom-stream"]
  audio["fathomdigital-audio"]
  cli["fathomdigital-cli"]
  core["fathomdigital-core"]
  dsp["fathomdigital-dsp"]
  fec["fathomdigital-fec"]
  modes["fathomdigital-modes"]
  rig["fathomdigital-rig"]
  files["fathomdigital-files"]
  winlink["fathomdigital-winlink"]
  server["fathomdigital-server"]
  wasm["fathomdigital-wasm"]

  audio --> shared_audio
  audio --> core
  cli --> audio
  cli --> core
  cli --> modes
  cli --> rig
  cli --> server
  cli --> winlink
  cli --> shared_stream
  dsp --> shared_dsp
  fec --> shared_fec
  modes --> core
  modes --> fec
  rig --> shared_client
  rig --> shared_rig
  server --> audio
  server --> core
  server --> dsp
  server --> modes
  server --> rig
  server --> shared_stream
  desktop["src-tauri"]
  desktop --> audio
  desktop --> core
  desktop --> files
  desktop --> server
  desktop --> winlink
  winlink --> core
  winlink --> files
  wasm --> core
  wasm --> dsp
  wasm --> modes
```

The DSP and FEC adapters reuse `fathom-dsp` and `fathom-fec`. Keep shared primitives independent of the mode catalog. The rig tests also use `fathom-stationd` to simulate station ownership.

| Crate | Job |
| --- | --- |
| `fathomdigital-core` | `ModeDecoder`, `ModeEncoder`, `ModeRegistry`, `AudioRingBuffer`, `WaterfallFrame`, `PassbandOverlay` |
| `fathomdigital-dsp` | Hann window, planned FFT, Goertzel, `map_parallel` |
| `fathomdigital-fec` | CRC-16/ISO-HDLC and the rate-1/2 K=7 code (generators 171 and 133 octal) |
| `fathomdigital-audio` | `SpscRing`, capture overrun, playback underrun |
| `fathomdigital-files` | `Files`: transfers over FathomModem's native port, their states and the received files. See [files.md](files.md) |
| `fathomdigital-winlink` | Winlink messages: the B2F format, LZHUF, a session with a gateway, the ways to one, and the messages kept here. See [Winlink](#winlink) |
| `fathomdigital-rig` | `Cat`, `MemoryRig`, `RigLink`, `ModemEndpoint`, `TncEndpoint` |
| `fathomdigital-modes` | Static catalog, `open_decoder`, `open_encoder`, RTTY, AX.25 FCS, channel probe, receive-only KISS/AX.25/APRS (`packet`) |
| `fathomdigital-server` | JSON messages, `Session`, loopback `BindAddr`, `receive` (live audio to spectrum lines and text), `transmit`, `compose` (one message from the window), `mail` (APRS messages over a KISS TNC) |
| `fathomdigital-wasm` | Catalog plus one waterfall column for the page |
| `fathomdigital-cli` | `version`, `modes`, `decode`, `encode`, `listen`, `send`, `devices`, `mail`, `macro`, `files`, `winlink`, and the receive-only `packet` monitor |

## Real-time audio

Two threads share the sound device, and neither is the decoder.

```text
capture callback --push_capture--> [ SPSC capture ] --pop--> DSP thread
DSP thread       --push----------> [ SPSC playback ] --pop_playback--> playback callback
DSP thread       --map_parallel--> one worker per ModeDecoder
DSP thread       --Spectrum------> waterfall column (UI thread uploads it)
```

Rules:

- The capture callback calls `AudioPipeline::push_capture` and returns. If the ring cannot take the whole block, the extra samples are dropped and `capture_overruns` increments. The callback does not free old samples by moving the consumer index. That would put two writers on the read counter and break the SPSC protocol.
- The playback callback calls `AudioPipeline::pop_playback`. A short read is filled with silence and `playback_underruns` increments.
- The DSP thread is the consumer of the capture ring and the producer of the playback ring. A short `pop_slice` there means "no audio yet", not an underrun.
- No allocation, no lock, and no decode on either callback. Decoder output allocates only when a `DecodeEvent` exists. FFT scratch lives inside `Spectrum` from `Spectrum::new`.

`samples_for` picks a power-of-two capacity from a sample rate and a latency. 48 kHz and 100 ms is 8192 samples. The shared `fathom-audio` crate provides device streams and the ring implementation. Keep the device callbacks limited to the rings.

A later waterfall path is a third SPSC of slot indices (`SpscRing<u16>`) into a fixed pool of `WaterfallFrame` buffers. The frame itself is not `Copy`, so it does not go in the sample ring. The DSP thread fills a free slot and pushes the index. The UI thread pops the index, uploads that column, and returns the index to the free ring. That keeps the GPU upload off the audio callback and keeps the column buffers recycled.

## Lock-free ring

`SpscRing<T: Copy>` is a power-of-two buffer. The producer loads `read` with acquire, writes only into the free prefix, then stores `write` with release. The consumer loads `write` with acquire, reads only that prefix, then stores `read` with release. Indices are free-running `usize` counters, so the full capacity is usable: full means `write - read == capacity`.

`Sync` is implemented only for `T: Copy + Send`, and only under that single-producer, single-consumer rule. A third thread may load `len` for a meter. It must not push or pop.

The [audio pipeline](../crates/fathomdigital-audio/src/pipeline.rs) shares `SpscRing<f32>` buffers with the capture and playback callbacks. The core [AudioRingBuffer trait](../crates/fathomdigital-core/src/audio.rs) specifies the no-allocation and no-lock constraints.

## Scheduler and DSP

`map_parallel` runs a closure over `&mut [T]` and keeps input order. Two or more items use Rayon on native targets. One item, and every `wasm32` build, runs inline. `Session::push_audio` uses it so each installed `ModeDecoder` sees the same block on its own worker. Decoders are `Send` and are not shared.

`Spectrum` plans a power-of-two complex FFT of a real buffer (imaginary part zero), applies a symmetric Hann window, and writes magnitude-squared bins. The plan, the window, and the scratch buffer are allocated in `new`. `power` only fills those buffers. `power_db` is `10 log10` with a floor at 1e-20 so a silent bin stays finite.

`goertzel_power` is the single-bin tool for a tone probe and, later, for a narrow correlator. It does not allocate.

The bench target `crates/fathomdigital-dsp/benches/spectrum.rs` times a 4096-point plan. It is the pattern for later codec benches: a fixed plan, a reused output buffer, and a printed elapsed time.

## Modes

`ModeInfo` is the static record: id, family, display name, status, nominal waterfall width, and a short citation. `ModeRegistry` rejects an empty id, an empty name, a non-finite width, and a duplicate id.

`ModeStatus` is one of:

- `Planned` — public specification, codec not in this tree yet.
- `FathomModem` — the waveform runs in FathomModem. This process keeps the session.
- `ExternalTnc` — closed protocol, TCP only.
- `InTree` — a codec in this workspace whose golden vector passes. RTTY, PSK, QPSK, packet audio, FT8, FT4, JS8, WSPR, JT65, JT9 and JT4 today. The channel probe uses it too, and is not in the catalog.

`ModeDecoder::push_samples` appends to a caller-owned `Vec<DecodeEvent>`. `ModeEncoder::encode` appends to a caller-owned sample buffer and leaves that buffer unchanged on error.

`open_decoder` and `open_encoder` return the codec, or say why there is none: `NotImplemented`, `ModemOnly`, or `ExternalOnly`. The probe is constructed with `probe_decoder` / `probe_encoder` so tests can run the whole path without a real mode.

The probe is 160 samples at 8 kHz (20 ms). A `1` is a 1 kHz tone at amplitude 0.5. A `0` is silence. The decoder assumes the block is aligned, which is enough to prove the ring, the session, and the traits. Clock recovery is per mode and is not this type.

The RTTY receiver mixes each tone to zero and sums it over one bit. A character starts where the stronger tone changes from mark to space, and its bits are read when the sum holds exactly one bit. Each tone's recent peak sets the decision level, so one faded tone does not stop reception. Text prints once three characters in a row average enough contrast between the tones. At 45.45 baud, simulated white noise gives about 1 % wrong characters at −4 dB in 2500 Hz and 8 % at −6 dB, and ten minutes of noise alone prints 3 characters at most. A 48 kHz input takes about 0.3 % of one core on x86_64. Raspberry Pi 5 not tested.

`RttyFinder` averages the spectrum of the last eight seconds every two seconds and lists places where two tones stand a usual shift apart. It reads each at every speed and both ways round. It keeps the settings that give the best run of characters, and only when both tones are keyed against each other. Each signal then has its own receiver, started from the beginning of that run. Signals whose tones are within 60 Hz of each other are not separated.

FT8 and FT4 are read a period at a time. `Periods` cuts live audio on the UTC clock, and lets go of a period 0.9 s after the usual end, so that it is read before the next one starts. `PeriodDecoder` then works on complex samples at 12 kHz:

1. Look for the known tones on a grid of a quarter tone in time and an eighth in frequency. Runs of three or four known tones are added up with their phase.
2. Bring each candidate down to 32 samples a tone and line it up closely. If the known tones do not stand out, stop there.
3. Make soft bits from single tones, pairs, and groups of three (FT8) or four (FT4). Correct them by belief propagation, then, from the second look on, by ordered statistics.
4. Refuse a message that passes the check sum but whose tones do not stand out. One word in 16,000 passes by chance.
5. Take each signal out of the audio, following its fading, and look again, up to three times.
6. Look once more within 25 Hz of the chosen place with more candidates and the settings of `deep`. In simulated noise this lifts `fast` from 27 to 68 % of the FT8 messages read at −21 dB there, and from 70 to 92 % at −20 dB. It adds about 0.15 s to a period. `normal` and `deep` gain little.
7. There, try what is known as well (`Expected`). The operator's own call and the kind of message are 32 bits of 77, and with the station being answered 61. The closing words `RR73`, `73` and `RRR` are then known in full. In a contest the exchange has its own form. The tones of what was assumed say nothing about the rest, so only the other tones count, and one such message is accepted in a period.
8. There, add the soft bits of a signal to those of the same place one or two turns before, for a message that is sent again. The check sum and the tones have to be right as usual.
9. With `normal` and `deep`, do the same for every signal of the band, except that a message from the station being answered is expected only at the chosen place. Elsewhere only the operator's own call is assumed, in one message a period, which has to stand out more than at the chosen place (FT8 1.15 times, FT4 1.3 times) and may not lie beside a signal that was read. Nothing of this is tried in the first look, nor are uncertain bits tried out there, because a strong signal can pass for others until it is taken out. The 120 clearest signals that were not read are kept for the next turn.

In simulated white noise half of the messages are read at −21.3 dB (FT8) and −17.5 dB (FT4), against −20.8 and −17.5 dB in the article. A period with 12 weak signals takes about 0.4 s for FT8 and 0.3 s for FT4 on four x86_64 cores. `cargo run --release -p fathomdigital-modes --example ft_report` measures this.

What is known helps at the chosen place, in simulated white noise with `normal`:

| Half are read at | FT8 | FT4 |
| --- | ---: | ---: |
| Nothing known | −21.4 dB | −17.6 dB |
| Own call known | −21.9 dB | −18.0 dB |
| Both calls known | −23.1 dB | −19.0 dB |
| The same message a turn before | −22.2 dB | −18.5 dB |
| Both calls, and a turn before | −23.4 dB | −19.3 dB |

Over the whole band, with twelve signals in a period, in 12 periods at each level, `normal`:

| Read | FT8 at −22 dB | FT8 at −21 dB | FT4 at −18 dB | FT4 at −17 dB |
| --- | ---: | ---: | ---: | ---: |
| Every message, nothing known | 19 % | 67 % | 31 % | 72 % |
| Every message, the same ones a turn before | 58 % | 76 % | 65 % | 78 % |
| One message for the operator, call not known | 8 % | 67 % | 25 % | 67 % |
| One message for the operator, call known | 33 % | 92 % | 25 % | 92 % |

A period takes about as long as before. Made-up messages: none that assumed the operator's call in 432 FT8 and 672 FT4 periods with signals and 736 of noise alone, and none from two periods in 420 with signals and 280 of noise.

Each number of the chosen place comes from 16 to 40 periods at each level, so it can be off by a few tenths. Wrong messages stay rare: with all of it known, 2 in 240 FT8 periods with a signal and none in 160 of noise, and for FT4 2 in 96 and none in 64. A closing word has no check sum of its own left, so a station whose call differs by one letter can still pass for the one expected. `fast` needs about 0.7 dB more. FT8 may start up to 2.4 s late in a file, and FT4 1 s. Only our own encoder has been used, so signals of another program, off-air signals and Raspberry Pi 5 are not tested.

JS8 goes through the same decoder with other known tones, another code (174 bits for 87) and a check sum of 12 bits. Its tones are not smoothed. Steps 5 and 6 are the same. Nothing is assumed, no uncertain bits are tried out and no periods are added up, because the shorter check sum would let more wrong messages through. What a frame says is in `fathomdigital-js8`, without audio or clock. A `Joiner` puts the frames of a station together by their place, and gives up a message after three missing periods. In simulated white noise, 8 to 10 of 10 messages are read at −23 dB (slow), −20 dB (normal), −18 dB (fast) and −15 dB (turbo).

WSPR is read a period at a time too, 2.5 s after the usual end of its signals. Its decoder works on complex samples at 375 Hz around 1500 Hz:

1. Half of what each tone says is known. Look for places where the louder tones agree with it, on a grid of half a tone in frequency and a quarter in time, with up to 4 Hz of drift either way over the transmission.
2. Line each candidate up in time, frequency and drift.
3. Make soft bits from single tones, then from pairs and groups of three, whose phases hold together on a steady path.
4. The code has a constraint length of 32, too long to follow every state. Explore the tree of messages from the most likely branch on, for at most 50,000 steps.
5. Refuse a message that agrees too little with what was heard. WSPR has no check sum.
6. Take what was read out of the audio, following its fading, and look once more.

In simulated white noise about 40 % of the messages are read at −30 dB, 70 % at −29 dB and 98 % at −28 dB, against a limit of about −27 dB named by the ARRL. A period with ten weak signals takes about 0.6 s on four x86_64 cores. In 160 periods of noise alone nothing was read. `cargo run --release -p fathomdigital-modes --example wspr_report` measures this. Only our own encoder has been used. Signals of another program, off-air signals and Raspberry Pi 5 are not tested.

JT65, JT9 and JT4 are read a minute at a time by one decoder, 3.5 s after the usual end of their signals:

1. Some tones are known: 63 of the 126 of JT65, 16 of the 85 of JT9, and half of what each tone of JT4 says. Look for places where they stand out, and line each up in time, frequency and drift, first by the known tones and then by all.
2. Weigh how likely each possible tone is against the noise around the signal. One tone in twenty may be anything, so that another signal on top does not spoil a message, and one far stronger than the known tones is not counted.
3. JT65 has a Reed-Solomon code. Leave out 37 to 47 of the 63 symbols, the doubtful ones first and a little at random, and correct the rest, up to 30,000 times. JT9 and JT4 have the code of WSPR.
4. None has a check sum. Take a message only when it explains what was heard e⁶² times better than noise does. The best of all 2⁷² messages would reach about e⁵⁰ by chance. Refuse the 64 words of JT65 whose symbols are all equal, since a steady tone looks like one, and those that differ from another message of the minute by the same amount in every symbol.
5. Take what was read out of the audio and look again, up to six times in all. A place beside a signal that is 5 dB stronger waits until that one is gone, since what a strong signal leaves beside its tones can look like a message.

The shorthand messages of JT65 are looked for last, in what is left. Two tones have to take turns every 1.486 s for the whole transmission. The measure is a sum of differences over the root of the sum of their squares, which noise exceeds by chance about once in 10,000 minutes at most. Half of them are read at −27 dB in JT65A.

They are sent as FT8 is, one press for one period (`turn`). A signal starts 1 s into the minute and can be joined up to 5 s late.

In simulated white noise, half of the messages are read at about −25 dB for JT65A, −26.3 dB for JT9A and −24 dB for JT4A, and at least 95 % one decibel above that. A minute with ten weak signals takes 1 to 3 s on four x86_64 cores. In 60 minutes of noise alone for each of six kinds nothing was read. In 180 minutes of JT65A with 14 signals each, 45 Hz apart and up to 22 dB apart in strength, more than 99 % were read and nothing else. `cargo run --release -p fathomdigital-modes --example jt_report -- jt65-a` measures this. The tones match the examples printed in the three descriptions. Otherwise only our own encoder has been used. Paths that spread a signal, signals of another program, off-air signals and Raspberry Pi 5 are not tested.

`ax25_fcs` is the ISO-HDLC CRC used by AX.25, little-endian on the wire. A frame that already carries its FCS checks as `0x0F47`.

## Digital voice

The FreeDV receiver finds symbols by the part of each that is sent twice. The same shows how far off the carriers are, up to half the 62.5 Hz between them. A signal that is a whole carrier off looks the same there, but then each frame is the opposite of the next, and so it is refused and named. Networks turn the 56 numbers of a frame of 40 ms into four sets of 20 features, and those into speech at 16 kHz. Weights are kept as published, in 8 bits for the large layers. `scripts/pack-freedv.py` packs them and checks that each is within half a step of the weight before rounding.

The measure is the one that the networks were trained with: the difference between the features that were sent and those that came out. The tests make made-up vowels into a signal. In simulated white noise, at a level in 3000 Hz:

| Signal over noise | Difference | Measured by the receiver |
| ---: | ---: | ---: |
| no noise | 0.057 | 16 dB |
| 10 dB | 0.077 | 12 dB |
| 5 dB | 0.107 | 7 dB |
| 0 dB | 0.174 | 2 dB |
| −2 dB | 0.234 | −1 dB |

At −4 dB nothing useful comes out. The published receiver is to stay below 0.10 for a clean signal of real speech, by its own test. Offsets of 25 Hz and clocks that are 120 parts in a million apart do no harm, a hole of half a second is got over, and a minute of noise starts nothing. Not tested: fading paths, real sound cards, off-air signals and Raspberry Pi 5.

To send, 10 ms of speech give 18 numbers for the spectrum, the pitch from a small network, and how voiced it is (`hear`). Four of these sets become the 56 numbers of a frame (`send`). Over 11 s of a real voice, the spectrum is within 0.001 of what the published program finds, and the pitch and voicing within 0.01 on average. Ten recorded voices of 50 s in all went both ways between FathomDigital and the published program, as files. Its receiver gave 0.067 as the mean square difference of the 18 numbers for our signal and 0.055 for its own. Sending takes under 2% of one x86_64 core.

`fathomdigital-server::microphone` gives the signal piece by piece while the radio is keyed. Up to 250 ms from before the radio was ready are kept, which also bridges the differences between two sound devices. The radio is keyed only once the microphone gives sound, and one that gives nothing for a second ends the transmission.

Speech is played by a device that the operator chose, on a thread of its own. It is refused when it is the output that feeds the radio. When the two sound cards drift apart, a short piece is left out or a short pause comes in.

## Cost of listening

`cargo run --release -p fathomdigital-server --example load -- 60` gives each mode its own test signals, heavy noise and silence in the blocks of 50 ms that the app uses, and prints processor time, the longest block and memory. A second number adds busy threads. On one x86_64 cloud core at 2.3 GHz, for 60 s of audio each:

| Mode | Of one core, at most | Longest block | The same beside 4 busy threads on 4 cores |
| --- | ---: | ---: | ---: |
| Every PSK signal, with three signals | 3.5% | 138 ms | 227 ms |
| Every RTTY signal, with three signals | 12.6% | 364 ms | 513 ms |
| SSTV, in noise | 1.9% | 11 ms | 26 ms |
| Packet 9600, at 48 kHz | 0.9% | 1 ms | 5 ms |
| Every DominoEX, THOR and MFSK signal | 4.1% | 5 ms | not measured |
| FreeDV, while speech comes in | 4.1% | 6 ms | not measured |
| All others | under 0.6% | under 5 ms | under 5 ms |

The process stayed under 15 MB, and under 20 MB with FreeDV, whose weights are 2.6 MB of the program. The finders read the last seconds again whenever they look for new signals, so one block can take longer than it lasts. During the first measurement, beside a compiler, one took 968 ms. The buffer for a sound card therefore holds 4 s, and the station is asked for its longest queue. This adds no delay, since a reader that keeps up empties it at once. FT8 and FT4 are measured above. Raspberry Pi 5 is not tested.

Nominal bandwidths in the catalog are waterfall placeholders. The roadmap says when a real tone table replaces them.

## Packet receive

`fathomdigital_modes::packet` is the receive side of FathomPacket. It takes bytes from a KISS TNC and produces reports. `packet::audio` does the same for a sound signal, so no TNC is needed. The catalog row `ax25` stays `Planned` until a supervised transmit path exists.

The audio receiver mixes each tone to zero and sums it over one bit. At 1200 baud it makes five decisions with different weights for the two tones, because FM equipment often favours one. At 300 baud it listens at 43 tunings 45 Hz apart, so that the lower tone may lie anywhere from 520 to 2410 Hz. Each decision has its own bit clock and looks for flags, bit stuffing and a correct check sequence. A frame found by several is reported once. The command line only receives: no command sends packet audio.

| Layer | Source document | What is read |
| --- | --- | --- |
| `kiss` | Chepponis and Karn, "The KISS TNC", 1987 | `FEND`/`FESC` framing, port and command nibbles. Parameter frames are skipped. A bad escape or a frame over 2048 bytes is dropped and counted |
| `ax25` | TAPR AX.25 2.2, 1998 | Destination, source, up to eight digipeaters with the has-been-repeated bit, modulo-8 control, PID. `parse_with_fcs` checks the FCS for frames that still carry it |
| `aprs` | APRS Protocol Reference 1.0.1, 2000, and 1.2 draft c, 2024 | Positions (`!`, `=`, `/`, `@`), uncompressed with ambiguity and compressed; status (`>`); messages, acks and rejects (`:`); objects (`;`) and items (`)`); weather without a position (`_`); telemetry (`T`); packets a gateway passed on (`}`) |
| `extra` | The same, chapters 5 to 7, 9, 12 and 13 | Course and speed, altitude, radio range, `!DAO!` precision, weather, and telemetry in both forms with its names, units, scale and bit sense |
| `symbols` | The same, appendix 2 | What each symbol stands for |
| `stations` | | The latest position, track, status, weather and telemetry of each station, object and item, in memory, at most 1000 |

Mic-E reports are decoded from the destination address and information field together: latitude, message bits, hemisphere and longitude offset from the destination, then longitude, speed, course and symbol. A mix of standard and custom message bits reads as `Unknown`. Raw NMEA and raw weather instruments are named and left undecoded, so the station is still listed without a position. An ambiguous position is reported at the centre of the area it names, with `precision_m` half its side. `Receiver` marks a copy of the same source, destination and information heard within 30 s as a duplicate, which is how a digipeated copy shows. Units become metric, and what a station does not say stays missing instead of becoming zero. Wind with a position is read in knots, as the reference has it, and in miles an hour without one. A packet that a gateway passed on is listed under its first sender, one level deep. Telemetry names count only from the station they are about, so another cannot rename its values. Direction-finding bearings, the shapes of area objects, storm data and Mic-E type codes stay in the comment as sent.

With `--publish`, and in the window with **Give … to the station** on, `StationNews::map_notice` turns each non-duplicate position into a `MapNotice` with ID `aprs:<source>` (`aprs:object:<name>` for an object), the track so far as its path, the reported coordinates, `precision_m` as kilometres, and the reception time when the frame came from a live TNC. A file has no reception time, so none is sent.

Nothing on this path writes to the TNC. The CLI's `packet --kiss` refuses a non-loopback address through `TncEndpoint`. Digipeating, APRS-IS and position sharing are separate, opt-in features that do not exist yet.

### Messages

`packet::mailbox` holds the inbox and outbox. It keeps records and builds frames, and never sends. An outgoing message moves from `queued` to `sending`, `sent` and `acknowledged`, or to `expired` or `failed`. An answer counts only from the addressee, to the call the message was sent under, quoting its number. A late acknowledgement still counts.

The CLI's `mail` saves `sending` before the first byte leaves and `sent` after the last, so a message that was cut off never looks unsent. Every change is a read and a write of the file under a lock, and the new file replaces the old one whole. One operator command hands over one frame. There are no automatic repeats or acknowledgements, because each would be a transmission nobody started.

### Winlink

`fathomdigital-winlink` is one client, for the window and the command line.

- `message` and `lzhuf` turn a message into the bytes of a B2F message and back. A length, a CRC and a checksum of each block have to match before a message is kept.
- `session` is one exchange over any `Pipe`, as the calling station or the one that is called. Only a gateway gets all that waits. Another station gets what is addressed to itself alone. The two sides take turns. A message counts as delivered when the next command of the gateway comes, because nothing before that says that it arrived whole.
- `ways` opens a `Pipe`: TCP, a TNC program with the AGWPE interface, or a session of FathomModem over its native port. The last two take loopback addresses only.
- `book` keeps a list and one file for each message. Each change is made under a lock, and one session at a time has a claim on the folder.
- `desk` serves the window. Its `Connect` and `Wait` are the only requests that open a connection or key anything, for one session each. The shell refuses both while the window is hidden, and hiding or closing the window ends a session.

The internet is refused in `desk` until the operator turned it on, whatever asks. The password is held for one session and is in no file, log or message. FathomModem tells every program on its port about a session, so `fathomdigital-files` leaves alone one that another program started.

The tests talk to made-up gateways on loopback. One more, with FathomModem's channel simulator, runs when asked: `FATHOMMODEM=/path/to/fathommodem cargo test -p fathomdigital-winlink -- --ignored`.

## FEC

`fathomdigital-fec` is the small, specified math that more than one mode will share.

- CRC-16/ISO-HDLC, the AX.25 frame check. The check value for `"123456789"` is `0x906E`.
- Rate-1/2, constraint length 7, generators `0o171` and `0o133`, with a 6-bit zero tail and a hard-decision Viterbi decoder. A hand-computed vector locks the generators. Soft metrics arrive with the first mode that needs them.

Nothing here is copied from a modem source tree. The polynomials and the CRC parameters are published constants.

## Waterfall

The column type is `WaterfallFrame`: one `u8` per positive FFT bin, plus `db_min`, `db_max`, the sample rate, and hertz per bin. `quantize_db` maps the dB span onto 0..=255. A flat or invalid span stores zeros so the display stays dark.

The GPU contract, shared with FathomCW, FathomModem, and FathomLogger, is in [shared-ui-spec.md](shared-ui-spec.md). Short version:

- WebGL2 is the baseline renderer. WebGPU is optional. A software GL driver (llvmpipe, swiftshader, and the other well-known software rasterizers) is refused, and the CPU path draws the column instead.
- History is a ring texture. A new spectrum line is one row upload. Scrolling is a head index. Changing the palette uploads 256 texels, not the history.
- The shader samples with nearest filtering. The canvas backing store is CSS pixels times `devicePixelRatio`, so the column stays crisp.
- Passbands and decode markers are `PassbandOverlay` data drawn in a vector layer above the texture, not burned into the spectrogram.
- The display refreshes at 60–120 fps. New rows arrive at the FFT hop rate, which is slower. A frame with no new row still redraws, so overlays and resizes stay smooth. A late paint is dropped. Audio is not.

`fathomdigital-wasm::waterfall_column` is the allocating JS-shaped helper: plan, power, dB, quantize. The native hot path keeps the `Spectrum` and writes into a recycled frame.

## Rig, FathomModem, and TNCs

`Cat` reads and sets the dial and the emission, and it is the only PTT surface. `MemoryRig` starts at 14.074 MHz, USB, PTT released. `Session` stores a requested dial and does not call `set_ptt`. Only an operator-started transmission may key the radio. Release PTT after playback.

`fathomdigital_server::transmit` is that path. The caller opens the sound device and encodes the text, then asks for the transmitter, so neither can fail with the radio keyed. It arms a `RigLink`, keys, waits the lead time, plays, waits until the device has taken everything, waits the tail time and unkeys. Only 250 ms of audio is ever queued. Every 20 ms it checks for a stop and that the switch is still keyed. A failed or stalled device, the watchdog, a signal and a panic all unkey. A key the station ends stops the audio and is reported as such. The CLI's `send` uses it, and refuses a message longer than its own limit or the station's.

`fathomdigital_core::macros` holds saved messages and fills in their fields. Filling one in only makes text. A missing or unknown field is an error, and the contact's fields are not saved.

`RigLink` starts passive. When the station answers, `transmit_switch` requires its lease. A refusal ends the request. The direct loopback `rigctld` fallback applies only when the station is absent.

`ModemEndpoint` is raw TCP, not HTTP. FathomModem listens on four consecutive ports from a base. The default base is 8300 on `127.0.0.1`: command `8300`, data `8301`, KISS `8302`, and the native JSON API `8303` (one JSON object per line). `ModemEndpoint::parse` takes `host:port` of that API (`127.0.0.1:8303` or `localhost:8303`) and fills the three ports below it. An `http://` origin is rejected. Any host other than loopback is rejected. A LAN modem is an explicit later opt-in, matching the session bind. This crate does not open the sockets.

`TncEndpoint` is `host:port` plus a `TncKind`: KISS, AGWPE, VARA, PACTOR, CLOVER, or G-TOR. Non-loopback addresses need `allow_lan`. The documented KISS default is `127.0.0.1:8302`, the same socket as `ModemEndpoint::loopback().kiss`. Port 8300 is FathomModem's command port. This crate does not open the socket.

Dial frequency zero is an error. There is no upper cap in the type: the radio, not this crate, decides which band it can tune.

## Session

`BindAddr` defaults to `127.0.0.1:7422`. `parse` rejects `0.0.0.0` and other non-loopback addresses unless `allow_lan` is set. No socket is opened. `fathomdigital-server status` prints the bind and the catalog size and exits. `fathomdigital-server serve` exits with status 2 until the audio runtime exists, so a half-wired process cannot sit on the port.

`ClientMessage` is `list_modes`, `select`, `set_dial`, and `transmit_text`. There is no PTT message. `transmit_text` encodes with an installed in-tree encoder whose id is selected, or it returns an error and leaves the playback buffer empty. Selecting FT8 today is the error path: the catalog knows the mode, and there is no encoder.

JSON uses an internally tagged `type` field in snake_case, which is the shape the React client will speak.

## WASM and the command line

`fathomdigital-wasm` is an `rlib` so the host test run covers it. The `cdylib` and wasm-bindgen exports arrive with the Tauri shell, wrapping `mode_catalog` and `waterfall_column`.

`fathomdigital` (the CLI crate) prints the version or the catalog, reads and writes RTTY in WAV files, and monitors packet. `listen` decodes a sound device or a loopback receive stream. A retune or a gap in a stream starts the decoder over, so halves of two signals are never joined. `send` transmits one message.

## Desktop shell

The shell in `src-tauri/` and the page in `web/` follow [shared-ui-spec.md](shared-ui-spec.md) and the suite stack: Tauri v2, a 1280×820 resizable window, React 19, TypeScript, Vite 8, Tailwind CSS v4, IBM Plex Sans and IBM Plex Mono, Radix UI, Lucide, and oxlint. The dev server port is 43118 so it can run next to FathomCW on 43117, FathomModem on 43119, and FathomLogger on 43120. The window identifier is `radio.fathom.digital`. Themes are System, Deep (`data-theme="deep"`), Night, and Daylight.

The Send button is the only control in the window that keys a radio for text. Files go out through FathomModem, which owns the radio.

- `fathomdigital-server::compose` turns one press of Send into one transmission. The audio exists and the sound device is open before the station is asked for the transmitter. A message that is longer than the limit is refused, not cut. Nothing repeats or waits in a queue.
- `web/sequence.ts` has the rules of **One press per contact** and **Repeat CQ** in FT8 and FT4, and `web/carry.ts` does what they say. Each message is an order of its own through `compose`. The next one is written only after the last one was sent whole and the other station's period was read. It knows only the station that the operator pressed for.
- **Stop sending**, Escape and closing the window unkey at once. The station's watchdog is set to the length of the message and 2 seconds.
- Send stays off until the operator has chosen one mode and a sound output, and while the test signals are on. The text stays in the box until the transmitter was granted.
- `fathomdigital-server::mail` listens to a KISS TNC for APRS messages. Sending and acknowledging hand one frame to the TNC, once, when the operator asks. The mailbox is the same file as `fathomdigital mail`.
- **Form** writes an ICS 213 general message into the text box. The operator still presses Send.
- Saved messages are the same file as `fathomdigital macro`. Choosing one only fills in the text box.

- `fathomdigital-server::receive` runs on its own thread. It reads a sound device, the audio stream of another Fathom app on this computer, or test signals that never leave the program. It sends 12 spectrum lines a second for 0 to 4000 Hz, and the text of each signal.
- A change of mode keeps the sound device open. Audio that was lost and a retuned receiver are shown between the lines of text.
- `web/decodes.ts` turns the text into rows. Each signal has its own open row, so signals that talk at the same time do not mix.
- The waterfall draws with WebGL2. On a software rasterizer it draws the same bytes on the CPU.
- An FT8 or FT4 message is encoded first and then waits for its period (`turn`). The station is asked for the transmitter 1 second before, so waiting holds nothing. A stop while waiting never keys. A period that is joined late loses its start and keeps its place in time.
- FT8, FT4, JS8, WSPR, JT65, JT9 and JT4 are read on a thread of their own (`periods`), and each period comes to the page as one message. Live audio never waits for it. FT8 is also read after 12 s of its period, at `fast`, unless the computer still has another one to read. The whole period follows with the same messages under the same names, and only the new ones go to the station. When two periods are waiting, the next one is left out and the window says so.
- Settings stay in the page's local storage. Receive starts with the window only if it was running when the window closed.

`src-tauri` is its own Cargo workspace, so the crates build without a system webview. The page opened in a browser shows made-up signals and is marked as a preview.
- An app that goes on listening with its window closed (`hidden`) leaves a file in its data folder. The next start asks there for the window, waits up to 3 seconds and ends, or starts as usual when nobody answers. Commands that send are refused in the shell while the window is hidden.

## What this scaffold implements

Implemented and tested: the traits, RTTY with its golden recordings, the catalog metadata, receive-only KISS, AX.25 and APRS decoding, the SPSC ring and the audio-thread drop policy, the FFT and Goertzel, the worker pool, the CRC and the K=7 code, the AX.25 FCS helper, the probe round-trip through a ring into a session, loopback policy for the bind, the modem, and the TNC, and the CLI listing.

The shared device and CAT adapters exist. The [roadmap](modes-roadmap.md) covers application audio integration and amateur codecs.
