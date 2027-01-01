# FathomSDR architecture

FathomSDR is the receive-only radio workspace. It owns capture adapters, virtual receiver placement, scanning and monitoring. Fathom supplies common DSP, device ownership, stream contracts, the waterfall and FathomMap. CW and Digital remain responsible for decoding their modes. It works on recordings, a sound input and SDR receivers.

## Implemented boundary

```text
plan arguments -> fathomsdr-cli -> fathomsdr-core -> ordered offsets in Hz
                                    Capture
                                    Channel
                                    Capture::plan
```

The CLI accepts a center frequency, complex sample rate, guard on each edge and one or more frequency and width pairs. The core uses integer Hz. For each requested channel, its signed offset is channel center minus capture center. A positive offset is above the center frequency. The usable bandwidth is the complex sample rate minus twice the guard.

A plan fits when twice the absolute offset plus channel width is at most the usable bandwidth. The comparison preserves half-Hz edges for odd widths. Overlapping receivers are valid because they can consume the same samples. A failure rejects the entire plan before the CLI prints any offsets. The planner assumes complex, centered I/Q. Real audio, analog filter roll-off and DC rejection need separate constraints before hardware operation.

## Recording format

Recordings are [SigMF](https://sigmf.org) pairs: `NAME.sigmf-meta` (JSON) and `NAME.sigmf-data` (raw samples). Data is complex and interleaved with I first, then Q. A positive-frequency tone therefore advances in phase. `WaveIq` reads the header of an I/Q recording that another program wrote as WAV, with the center and start from its `auxi` or `rcvr` chunk, and `fathomsdr import` copies its samples into such a pair. Values stay exact: 24 and 32-bit whole numbers become `cf32_le`, the latter with 24 bits kept.

| Field | Meaning |
| --- | --- |
| `global.core:datatype` | `cu8` (offset binary, RTL-SDR native), `ci8`, `ci16_le`, `ci16_be`, `cf32_le` or `cf32_be`. Real-valued types are rejected. |
| `global.core:sample_rate` | Complex samples per second. |
| `captures[].core:sample_start` | First sample of a segment. The first is 0 and they increase strictly. |
| `captures[].core:frequency` | RF centre in Hz. |
| `captures[].core:datetime` | UTC of the segment's first sample: ISO 8601 with `Z` or an offset. A time without a zone is rejected. |
| `captures[].fathom:gain_db` | Receiver gain in dB (extension). |
| `captures[].fathom:discontinuity` | `true` when samples were lost before this segment (extension). |

Every capture segment is a new tuning epoch. `BlockReader` returns blocks that never cross a segment. Each block carries the epoch, starting sample index, RF centre, sample rate, UTC of its first sample, gain, a clipped-sample count and a discontinuity flag. A segment counts as continuous only when both segments carry times and its anchor equals the previous anchor plus the elapsed samples, within one sample period. A missing time cannot prove continuity, so it counts as a discontinuity. Truncated data, data that stops before a declared segment and a failing source each end the stream with an error. A failing source includes a removed device.

`RecordingWriter` writes the same format. The caller starts a segment before the first samples and again on every retune, gain change or loss of samples, and can mark the loss even when the clock anchor looks continuous. Samples go in either as device bytes in the recording's datatype, kept exactly, or as floats encoded by rounding to the nearest code, so values beyond full scale record as clipped. A segment that never receives samples is not recorded. If a loss is marked and the receiver retunes before the next sample, the loss mark carries over to the new segment. `Recording::to_sigmf_meta` writes metadata that `from_sigmf_meta` reads back unchanged, with times in UTC to the nanosecond. The writer only records what it is handed and never opens a device.

Integer samples count as clipped at the full-scale code: 0 or 255 for `cu8`, and the type limits for signed integers. Float samples count as clipped at or beyond ±1.0. `Fanout` gives each consumer its own bounded queue. A consumer that falls behind loses its oldest blocks, then receives a single `Gap` with the dropped block and sample counts. Other consumers and capture are unaffected. When the source ends, each consumer drains its queue and then receives `Ended` once.

Streams to other programs use Fathom's [receive stream contract](https://github.com/fathomradio/fathom/blob/main/docs/receive-streams.md) through `fathom-stream`, which agrees on a version, payload and rate, queues blocks for each client and checks continuity. `iq_block` turns a capture block into an I/Q stream block with its samples unchanged. `AudioFeed` does the same for a `Listener`'s audio. It counts samples at the audio rate from the start of the source, so audio lost to a gap or left out by a closed squelch leaves a hole in the count, and the block after the hole is flagged. Its centre is the receiver's dial. `fathomsdr serve` publishes both on loopback.

### Live sources

The sources for a KiwiSDR and for SoapySDR, the trait `LiveSource` and the resampler `Steady` are in the foundation crate `fathom-receivers`, which FathomCW uses as well. `LiveSource` is what a receiver has to provide: read, tune, set the gain, and say what it is set to. It has no way to transmit. `Live` reads one on its own thread and yields the same blocks as a recording. Queued blocks hold about two seconds; when they are full, new blocks are dropped and the receiver is not kept waiting.

- A loss, dropped blocks, a retune or a gain change starts a new epoch, marked as a discontinuity. `start_sample` counts only the samples delivered; `utc_ns` includes the time lost.
- The first 0.15 s after a start or a retune is thrown away while the tuner settles, and with it as many samples as the driver hands over at once (`at_once`), which can be from before.
- The time comes from the computer's clock. Reads can only be late, so the least late one sets it. Each second the count is compared with the clock, and a difference over 0.1 s starts a new epoch. This also finds losses that a driver does not report. The time is therefore no better than the computer's clock and the driver's delay.
- A component of 0.99 or more counts as clipped, because drivers scale full scale to just under 1.
- A failed read, or three seconds without samples, ends the blocks with the reason.

`TestSource`, named `live:test`, makes its signals. `SoundSource`, named `live:sound`, is part of the command line and reads I and Q from two channels of a sound input through `fathom-audio`. It keeps 32-bit floats, since sound cards give 16 to 32 bits. A full buffer counts as a loss, an unplugged device ends the blocks, and tuning or gain is refused because a sound input has neither. The centre is what the operator says it is, or an offset from the dial of the station's radio. `Dial` follows that dial over the station's socket. It asks for nothing and tunes nothing, and when the station or the radio stops answering it keeps the last dial and says so. A source whose centre changes by itself starts a new epoch like a retune. The core library and the app view have no sound dependency. `fathomsdr record` writes the metadata again at each new epoch, so a recording that is cut off keeps its earlier segments.

`RtlSource`, named `live:rtl`, is also part of the command line. It is a client of `rtl_tcp`, which sends 12 bytes about the tuner and then `cu8` samples, and takes commands of 5 bytes. The source sends only the rate, frequency, gain, correction, direct sampling and bias supply. The server answers nothing, so rates, frequencies and the gain steps of each tuner are checked here. A refusal by the driver goes unseen. The server hands over 131,072 samples at once, half a second at the lowest rate. It drops its oldest samples without a word when the connection is too slow, and the comparison with the clock finds that. The bias supply is left alone unless asked for. It is switched off at the end and on an interrupt.

`KiwiSource`, named `live:kiwi`, is a client of a KiwiSDR over a WebSocket, with the crate `tungstenite` (MIT or Apache-2.0). It asks for one channel of I/Q, and sends only its name, the password, the frequency, the gain and a word each second that keeps the connection. A thread reads the connection, also while nothing takes the samples yet, and up to 200 packets wait. Each packet has a number, and a number that is missing counts as a loss. The first packet after a change of frequency has a mark, and all before it are left out, however long the way through the network is. A receiver that never sends the mark is believed after 2 s. Another mark says that the converter was overloaded, which the samples do not show, so a source can also say so through `LiveSource::overloaded`. The receiver tells its rate by its own clock, such as 12001.135, and `Steady` resamples that to the whole number it is meant to be, evenly to 45% of the rate on each side. Without this the audio rates would not be whole numbers. When a receiver ends the connection or refuses it, the reason is told and nothing connects again. Its text is never printed unless it is an address, and then without control characters.

A search and a scan can move the receiver through `Control`. `StationBand::tunings` and `captures` plan the centres, so that the outer 5% on each side and the centre itself hold no signal where that can be avoided. Blocks still from the last centre are left out. A moving scan listens for a whole dwell only once the noise of the new capture is known (`wait_for_floor`), or its first memory would pass unheard. A scan of one capture, and of a recording, runs as before.

`SoapySource`, named `live:soapy`, reaches Airspy, HackRF, SDRplay, RTL-SDR and others through SoapySDR and its Rust binding `soapysdr` (BSL-1.0 or Apache-2.0). It is behind the feature `soapy`, because it needs a C++ library. The samples are read as the receiver has them, in 8 or 16 bits or as floats, so a recording is exact and clipping can be seen. The rate, the frequency and the gain are read back from the driver, and one that settles more than 100 Hz away is refused. An overflow counts as a loss. Every call names the receiving direction, and the test's made-up driver writes down any that does not. The voltage on the antenna socket is a setting that each driver names in its own way, so the known names are tried, and the setting is read back. One of those names has the other direction in it, `bias_tx` of the HackRF. It switches the one socket the board has and does not transmit.

`Supply` holds a voltage that is on. Dropping it switches the voltage off, and an interrupt switches off all of them.

### Changes while it runs

`Control::try_tune` and `try_gain` wait for the reading thread and give what the receiver took. A refusal goes to the one who asked and leaves the receiver running, while `tune` ends the blocks, since a search cannot go on without it. `--control stdin` reads them from standard input.

`follow` says where the capture has to go for a dial. It stays while the filter is inside the inner 90%, also when the filter passes the centre, because each move loses a moment. Otherwise it goes `beside` the dial, a quarter of the rate away. `pipe` turns its `Listener` only when the first block from the new centre arrives. `mute` replaces the audio after the listener, so the squelch and its events go on.

`Converter` wraps a source and adds a fixed shift to every frequency on its way to the receiver. Nothing behind it knows, so recordings and streams have the frequencies on the air. The shift is refused together with direct sampling, which hears nothing above 28.8 MHz.

The `rtl_tcp` protocol, `librtlsdr` and the protocol of the KiwiSDR have no published specification apart from their source. That is under GPL-2.0-or-later, and was used under the [rules for outside code](../CONTRIBUTING.md#outside-code).

## Virtual receivers

`VirtualReceiver` turns one passband of a capture into audio. Its `ReceiverConfig` gives the dial frequency, bandwidth, demodulator and audio rate. The filters come from `fathom-dsp`, shared with the other Fathom apps.

```text
I/Q -> mixer -> filter and decimate (stages of at most 16) -> demodulator -> audio
```

| Demodulator | Passband | Audio |
| --- | --- | --- |
| `Am` | Centred on the dial. | Envelope minus a 30 ms carrier average. |
| `Fm { deviation_hz }` | Centred on the dial. | Phase step per sample, scaled so a full deviation gives 1.0. |
| `Usb` / `Lsb` | Above / below the dial. | The passband shifted up from the dial, real part. |
| `Cw { pitch_hz }` | Centred on the dial. | A carrier at the dial becomes a `pitch_hz` tone. |

The mixer moves the passband centre to 0 Hz. The total decimation is the input rate divided by the larger of the audio rate and twice the bandwidth, rounded down, so the audio rate is the input rate divided by that whole number. Where that is not whole, such as 21786.44 Hz from a capture at 196078 Hz, `Steady` takes the filtered passband down to the whole number below it, 21786 Hz, so that files and streams can state it exactly (`audio_rate()`). Broadcast FM does the same after its stereo decoder. It is split into stages of at most 16, largest first. A total with a prime factor above 16 stays in one stage. Each stage is a Hamming low-pass of up to 2047 taps. Earlier stages only keep aliases out of the passband. The last stage goes from passband to stopband in a quarter of the bandwidth. Several receivers can read the same blocks independently.

`process_block` follows the stream: a sample-rate change is an error, a new capture centre rebuilds the receiver on the same dial, and a discontinuity resets filter state. A passband outside the new capture is an error and leaves the receiver unchanged.

## Detection and scanning

`NoiseFloor` measures the capture's noise density. It averages 16 Blackman-windowed spectra of 1024 points and takes the median bin. That ignores signals while they fill less than half the capture. The median is corrected to the mean for 16-frame averages. At high rates it analyses at most about 100 frames a second. A retune or gap restarts it.

Each receiver reports the mean power of its filtered passband (`take_power`), its noise bandwidth (`noise_bandwidth_hz`, from the last filter stage) and how long its filters take to fill (`settle_samples`). Passband SNR is power over density times noise bandwidth. A carrier at a known SNR reads within a dB on AM, both sidebands and CW. `Squelch` opens at one SNR and closes below a lower one.

`Scanner` steps through `Memory` entries (a label, a `ReceiverConfig` and a lockout flag) on one capture, one receiver at a time. All timing is in samples, so a recording scans the same way every time.

| Step | Behaviour |
| --- | --- |
| Tune | Build the receiver, then wait for its filters to settle before measuring. A memory that does not fit the capture is reported once as `Unavailable` and skipped until the capture changes. Locked-out memories are skipped. |
| Dwell | Measure in windows (20 ms by default). If the squelch does not open within the dwell (150 ms), move on. |
| Open | Stay, and pass the receiver's audio through, until the squelch closes. |
| Hang | Stay muted for the hang time (1.5 s) in case the signal returns, then move on. |

A new capture centre or a gap restarts the floor and the current memory, and closes an open squelch. Events (`Tuned`, `Opened` with the SNR, `Closed`, `Unavailable`) carry the sample where they happened. Audio rates can differ between memories, so `Tuned` gives each memory's rate.

`fathomsdr scan` runs the scanner over a SigMF recording and prints the events. `examples/scan-net` is its synthetic test recording, and the core test `the_scan_example_is_reproducible` rebuilds it from a description, to within one 8-bit step. Set `FATHOMSDR_WRITE_EXAMPLES=1` to rewrite it.

`Hunt` listens at many stations of one capture at once, for `fathomsdr hunt`. It averages spectra with bins of at most 25 Hz over 0.2 s. The median bin is the noise, and the bins where a mode has its signal, over that noise, are its SNR. The best of the last 10 s counts, from 8 dB up. A hundred stations cost the same spectrum as one. The command takes the logger's list from the station (`band_markers`) and answers with `signals_heard`, both described in the [station API](https://github.com/fathomradio/fathom/blob/main/docs/station-api.md#signals-a-receiver-hears).

## Memory banks

A `Bank` is a CSV file whose first row names its columns, in any order. `label`, `frequency_hz`, `width_hz` and `mode` (`am`, `fm`, `usb`, `lsb`, `cw`) are required. `deviation_hz` (FM, default a fifth of the width), `pitch_hz` (CW, default 600), `grid`, `group` and `lockout` (`yes` or `no`) are optional. Fields holding a comma or quote are quoted, with quotes doubled. A label is unique within its group. An unknown column, wrong field count or invalid value refuses the whole file and names the line. Writing a bank and reading it back gives the same bank.

CHIRP lists map `FM`, `NFM` and `WFM` to 5, 2.5 and 75 kHz deviation with 16, 11 and 200 kHz widths, `AM` to 8 kHz, `USB` and `LSB` to 2.7 kHz and `CW` to 500 Hz. `Skip` `S` is a lockout. Tones, offsets and transmit settings are ignored on import. Exports set `Duplex` to `off`, which CHIRP defines as transmit disabled. The mapping follows CHIRP's published column descriptions and used none of its code.

## Noise treatment

Both parts are for listening and are off unless asked for. A decoder does better with the untouched audio.

`NoiseBlanker` works on the capture, before the receiver filters can stretch an impulse into a click. It predicts each sample from the two before it and silences the samples around an error more than five times the average. Narrow signals are predictable, so their peaks pass. A burst longer than 0.5 ms is taken for a new signal and let through.

`NoiseReducer` works on the audio in frames of 30 ms or a little more, using the shared FFT and windows. In each frequency bin, the noise is judged from the lowest power of the last 1.6 s, and the bin is lowered by up to the chosen depth when it holds little else. An unbroken tone looks like noise and is lowered too. The squelch still measures the passband before reduction. `Listener` keeps the reduced audio in step: spans and UTC still place each sample, and `finish` returns the last frame. Up to one frame before a retune or a loss is not kept.

`cargo run --release --locked -p fathomsdr-core --example noise_report` measures both on synthetic signals in a 192 kHz capture and prints the CPU cost on the computer it runs on. The table is the SNR of the audio in dB, with 12 dB reduction. Impulses are 25 µs long, 40 dB above the noise and 100 a second.

| Signal and passband SNR | Impulses | Off | Blanker | Reducer | Both |
| --- | --- | --- | --- | --- | --- |
| USB voice, 20 dB | None | 19.1 | 19.1 | 24.4 | 24.4 |
| USB voice, 20 dB | Yes | 0.9 | 18.6 | 4.5 | 23.4 |
| USB voice, 3 dB | None | 2.1 | 2.1 | 8.7 | 8.7 |
| USB voice, 3 dB | Yes | -16.0 | 2.0 | -16.7 | 8.6 |
| CW, 10 dB | None | 9.1 | 9.1 | 15.7 | 15.8 |
| CW, 10 dB | Yes | -9.2 | 9.0 | -8.6 | 15.7 |
| USB voice, 50 dB | None | 49.1 | 39.9 | 52.3 | 40.3 |
| USB voice, 50 dB | Yes | 30.8 | 28.0 | 34.3 | 28.0 |

The blanker clips the sudden start of a very strong signal, so on a clean, loud one it does more harm than good. The voice is a synthetic harmonic series, and the settings were chosen on these same signals. SNR here is not a measure of how clear speech sounds, and neither part has been tried on recorded air noise.


## Broadcast stations

`MultiplexDecoder` follows Recommendation ITU-R BS.450-4 (pilot-tone system). A second-order loop of 12 Hz locks to the 19 kHz pilot, looking at it once a millisecond through a Hann window so that the sound beside it does not count as noise. Twice its phase brings the difference signal down. De-emphasis runs before the decimation, where one pole matches the analog curve closely.

FM noise grows with frequency, so the difference signal is much noisier than the sum. The blend goes from mono at a pilot 14 dB over its noise to full stereo at 30 dB, over about 0.15 s. In a test with white noise at the antenna, the hiss stays about 35 dB under full scale over that whole range. Without noise the channels are more than 34 dB apart.

`StationScan` checks each channel that stands out of the noise. An FM station must keep an even level (a spread under 0.3, where noise has 0.52) and stand within 25 kHz of its channel on average. This leaves out the edges of strong neighbors. Tests space the stations as ITU-R BS.412 plans for: 7 dB between them at 300 kHz and 20 dB at 400 kHz. An AM station must show a carrier within 120 Hz of its channel that is stronger than everything around it. Shortwave is searched every 5 kHz inside the bands that the ITU gives to broadcasters in any of its regions, as amateurs and others send AM between them. One right at the center of the capture is marked, as many receivers make one there themselves.

Hearing one station in stereo from a 1.024 MS/s recording took 6.5% of one core of a cloud x86_64 machine. A Raspberry Pi 5 was not tested.

### Radio data

`RadioDataReceiver` follows the United States RBDS Standard of April 1998, the same system as CENELEC EN 50067, and the call letter table of NRSC-4-B. It mixes the multiplex down by 57 kHz and filters each bit with the receiver's half of the standard's shaping. A second-order loop about 15 Hz wide follows the phase, and the slope of the power on both sides of a bit follows the timing. A change of phase is a 1, so it does not matter which way up the loop locks.

Blocks are found when three of them fit within six. After that, one or two neighboring wrong bits are corrected. The code could correct five, but would then take noise for data far too often. A corrected block never sets the identity, the kind or the clock. In a text its characters count only when they come a second time. Reading starts over when 36 of the last 50 blocks, or 12 in a row, are bad.

The data changes nothing in the sound: the same recording gives the same audio file, byte for byte. It adds about 0.9% of one core of a cloud x86_64 machine to one station. A Raspberry Pi 5 was not tested. The two auxiliary character tables (Greek, Cyrillic, Hebrew and Arabic) and tagged artist and title are not read.

## Audio recordings

`Listener` follows a capture block by block with one receiver and keeps its audio for recording. Without a squelch it keeps everything after the filters settle. With one, it measures the passband SNR in 20 ms windows against the `NoiseFloor`, as the scanner does, and keeps audio only while the squelch is open. The floor needs 16 spectrum frames, so a signal present from the start of a capture opens the squelch once the floor is measured. A retune, a flagged discontinuity or `mark_lost` (for a `Gap` from `Fanout`) resets the receiver and starts a new run of audio. A passband that does not fit the current capture is reported once as `Unavailable` and records nothing until the capture changes.

A receiver hands a filter a few kilohertz wide only a small part of its full scale, often -60 to -90 dB, where 16 bits are too few and nobody hears it. So `AutoLevel` brings AM, sidebands and CW to half of full scale. It follows the strength of the filtered signal, up within about 2 ms and down over a second. An AM station is held by its carrier. The squelch and the SNR are measured before it. `audio`, `pipe`, `broadcast` and the app view use it, unless told `--fixed-level`. `VirtualReceiver` and `serve` leave it off, since their samples are floats for other programs.

`WavWriter` writes mono 16-bit PCM WAV at the receiver's audio rate, which must be a whole number of samples per second. Audio beyond ±1.0 is clipped. The header sizes are patched when the file is finished.

Each audio file has a JSON sidecar (`AudioLog`), format `fathomsdr-audio`, version 1:

| Field | Meaning |
| --- | --- |
| `audio_rate` | Audio samples per second. |
| `samples` | Audio samples in the file. |
| `complete` | `false` when capture samples were lost or the passband was unavailable at any point. |
| `receiver` | `dial_hz`, `bandwidth_hz`, `mode` (`am`, `fm`, `usb`, `lsb`, `cw`), and `deviation_hz` for FM or `pitch_hz` for CW. |
| `squelch` | `open_db` and `close_db`, or `null` when ungated. |
| `blanker` | `true` when impulses were silenced. |
| `noise_reduction_db` | Most noise reduction applied, or `null` when off. |
| `auto_level` | `true` when weak and strong signals were brought to the same loudness. |
| `spans[]` | One per continuous run: `audio_sample` (first sample of the run in the file), `source_sample` (capture sample it started at, before the filter delay), `utc` (that sample's time, or `null` for an untimed source) and `after_loss`. |

## Output to other decoders

`fathomsdr pipe` writes a `Listener`'s audio, or a receiver's filtered passband as I/Q, as raw s16le to standard output or to a UDP port on this computer. [The README](../README.md#pipe-a-receiver-into-a-decoder) gives the format. `VirtualReceiver::process_block_iq` is the same mixer and filters without the demodulator. `--rate` asks the receiver for the nearest rate at or above the one wanted and interpolates between those samples, so little is left at the images. Neither route carries device control.

The choice of outputs:

- **Standard output** reaches any program or file, and the system's own audio players.
- **UDP** reaches decoders that listen for audio on a port. Sends never wait: a full buffer drops the datagram and it is counted.
- **Sound devices and virtual cables** are reached through a player, not opened here. The CLI then needs no audio library, and it can never play into a radio's sound device by mistake or by default.
- **Fathom programs** use `serve`, which says when samples are missing or the receiver retunes. Raw samples cannot.

## Scheduled recordings

A `Schedule` holds entries of `NAME START SECONDS`, optionally `every=SECONDS` with `count=N` for a recurring entry and `center=HZ` for the centre frequency the recording needs. Names are letters, digits, `-` and `_`, and are unique. A recurring entry may not overlap itself. `occurrences` lists the occurrences that overlap a time window. `conflicts` lists overlapping occurrences whose entries need different centres, since one source cannot serve both.

`ScheduledRecorder` follows timed blocks from a source that is already running and copies each occurrence's samples into its own SigMF recording, in the source's datatype so values are kept exactly. Time comes from the blocks, never a wall clock, so a source always gives the same recordings. It writes a new segment on every retune and marks a discontinuity after a loss. Samples tuned to the wrong centre or at another sample rate are left out. Each finished occurrence reports its issues: missed, started late, ended early, samples lost, another frequency or rate, or untimed blocks. Lateness and earliness under one sample period are ignored. The scheduler never starts, stops or retunes a source. Live recording from hardware waits on [#2](https://github.com/fathomradio/fathomsdr/issues/2).

`fathomsdr schedule` applies a schedule file to a recording over the recording's span. It prints the plan and conflicts first, and `--check` stops there. It refuses before writing anything if an output already exists.

## Replay

`ReplayBuffer` keeps the newest blocks up to a sample budget, unchanged, so a replay carries the original epoch, centre, rate, gain and UTC. `latest` returns whole blocks from the newest epoch and stops at a retune, a gap or a flagged discontinuity. A `Replay` is a separate type from a live `Delivery`, so re-decoding a selection is not reported as a new live observation.

## App view

`web/` is a page over `crates/fathomsdr-web`, which builds the core for the browser. They play recordings, and a live receiver that `fathomsdr window` runs.

- `fathomsdr window` serves the built page on loopback and keeps the last part of the receiver's samples, at most 600 s and 256 MiB, as if it were a recording that grows at one end and is cut at the other. `GET /live` gives the kept range with its SigMF metadata, `GET /samples` the bytes of a range, and `POST /change` sets the center, gain or rate. A new rate opens the receiver again under a new `id`, and the page then opens it like another recording.
- A request must name this loopback address as its host and, when a browser gives an origin, come from the same one. A change always needs the origin. So a website cannot tune the receiver, also not through a name that points to this computer.
- The page asks for the state ten times a second. It hands new metadata to its workers before it uses the samples. Each waterfall line is worked out once and moves with the picture. Playback stays about half a second behind what arrives and starts again there when samples come late.

- `Workspace` holds one recording and its receivers. Its worker reads slices of the data file and passes the bytes with the capture sample they start at, so memory use does not grow with the recording. `BlockReader::starting_at` places a slice in the recording's segments, so retunes, losses and UTC hold wherever playback starts.
- `Spectrum` averages Blackman-windowed frames. A full-scale carrier reads 0 dBFS. Each waterfall column shows its strongest bin, so a narrow signal does not vanish in a wide capture. A line covers up to four frames from where it starts, so a brief signal between lines of a long recording can be missed; show a shorter time to see it.
- Every receiver is the same `Listener` the CLI uses. The page schedules all of them against one audio clock half a second ahead, and stops with a message if the device falls behind. A closed squelch leaves silence of the right length.
- `Engine` in `web/engine.ts` runs a `Workspace` in each of several workers: one per core less one, eight at most. A receiver stays in one worker. Waterfall lines go to whichever worker is free. The page itself only draws and plays, so it does not freeze on a wide recording. The workers start from blobs, which keeps the page's content policy in force in them.
- Starting from another place, or changing a receiver while playing, restarts the receivers, so nothing carries over from the audio before.
- With small reads the squelch can open up to 16384 samples later than in the CLI, because it waits for enough of the recording to measure the noise.

The build adds a content policy that lets the page load only its own files.

## Planned receive pipeline

```text
file or device -> timestamped I/Q blocks -> bounded history -> channel bank
                                       |                      |-> monitor audio
                                       |                      |-> CW or Digital
                                       +-> spectrum and waterfall
```

| Layer | Contract | Failure behavior |
| --- | --- | --- |
| Source | Open a recording or claim a named receiver through the station owner. Supply format, I/Q order, sample rate, RF center, gain and clock quality. | Validate capabilities before opening. Never expose TX functions. Report removal or clipping. |
| Stream | Tag each block with source ID, tuning epoch, starting sample index, count, UTC anchor and discontinuity flag. Use a monotonic sample clock within the epoch. | Start a new epoch on retune, reconfiguration or reconnect. Flush filter state and discard stale commands. |
| Channel bank | Validate the entire plan, then translate selected slices, filter and decimate before demodulation. Report effective rate, bandwidth and tuning correction per receiver. | Reject unsupported rates and unsafe filter margins before changing active channels. Preserve the previous plan on failure. |
| Fan-out | Give audio, waterfall, recorder, CW and Digital independent bounded queues. Keep raw samples off the low-rate station event bus. Negotiate stream formats and versions locally. | A stalled consumer drops its own stale blocks and reports a gap. A recorder marks incomplete segments. Never block device capture on a viewer. |
| Replay and scanning | Use the shared bounded buffer for replay. Preserve the original epoch and calibration. Support memories, dwell, squelch and confidence-tagged observations. | Isolate replay from live reporting. Require approval for retunes that would displace other receivers. Pause scanning while a shared capture is in use. |

## Equipment and interoperability

Start with deterministic I/Q files, then RTL-SDR. Evaluate Airspy, SDRplay, SoapySDR and receive-only HackRF through independently reviewed adapters. Keep hardware-specific libraries optional. Provide AM, FM, SSB and CW audio monitoring, spectrum recording and signal classification. Show calibrated measurements only with known calibration.

The station panel manages device selection and leases. FathomSDR owns the receiver UI and can run with a recording when station services are absent. Satellite may request an authorized receive slice. Map observations require a known location, source and age. Never infer a transmitter location from the receiver grid. Keep reporting disabled by default.

## Verification strategy

Use two synthetic carriers across the passband to check I/Q direction, filter rejection and tuning error. Test odd bandwidths, edge guards, overload, source removal, a blocked subscriber and replay through a retune. Measure latency, memory, CPU and dropped samples on desktop and Pi 5. Verify passive traces contain no PTT commands or transmitter-state queries.
