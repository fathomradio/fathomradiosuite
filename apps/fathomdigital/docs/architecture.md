# Architecture

FathomDigital turns sound-card audio into digital-mode text, and operator text back into audio, for the Fathom suite. The four applications are [FathomCW](https://github.com/fathomradio/fathomcw), FathomDigital, [FathomModem](https://github.com/fathomradio/fathommodem), and [FathomLogger](https://github.com/fathomradio/fathomlogger). The shared core is [fathomradio/fathom](https://github.com/fathomradio/fathom). FathomCW keeps keyboard CW and the skimmer. FathomModem keeps the HF data waveform used in place of a proprietary or legacy data modem. FathomLogger keeps the log. This process keeps the mode catalog, the keyboard and weak-signal codecs, the image modes, the Winlink session, and the shared waterfall.

The desktop shell is the same shape as FathomCW: a Tauri v2 window around a React UI, with a Rust core. The shell is not in this workspace yet. The crates below are the core it will link.

## Clean-room boundary

Codecs are written from published specifications, papers, and standards. GPL and LGPL source is not an input. `deny.toml` fails the build graph if a crate's license is outside the permissive set listed in the README.

The workspace does not vendor Hamlib. A future CAT transport speaks `rigctld` or links Hamlib dynamically.

Proprietary waveforms stop at `TncEndpoint`. The bytes on that socket are whatever the operator's TNC already speaks (KISS, AGWPE, or that TNC's own TCP API). This tree does not grow a second implementation of those waveforms.

## Crate graph

```text
fathomdigital-cli ───────► fathomdigital-modes ──► fathomdigital-core
                                    │
                                    └──────────► fathomdigital-fec

fathomdigital-wasm ──► fathomdigital-modes
        │
        └──────────► fathomdigital-dsp

fathomdigital-server ──► fathomdigital-modes
        │             ├─► fathomdigital-dsp
        │             ├─► fathomdigital-audio ──► fathomdigital-core
        │             └─► fathomdigital-rig

fathomdigital-dsp and fathomdigital-fec do not depend on the other crates.
```

`fathomdigital-dsp` and `fathomdigital-fec` are leaves so another Fathom app can take the same primitives later without pulling in the digital-mode catalog.

| Crate | Job |
| --- | --- |
| `fathomdigital-core` | `ModeDecoder`, `ModeEncoder`, `ModeRegistry`, `AudioRingBuffer`, `WaterfallFrame`, `PassbandOverlay` |
| `fathomdigital-dsp` | Hann window, planned FFT, Goertzel, `map_parallel` |
| `fathomdigital-fec` | CRC-16/ISO-HDLC and the rate-1/2 K=7 code (generators 171 and 133 octal) |
| `fathomdigital-audio` | `SpscRing`, capture overrun, playback underrun |
| `fathomdigital-rig` | `Cat`, `MemoryRig`, `ModemEndpoint`, `TncEndpoint` |
| `fathomdigital-modes` | Static catalog, `open_decoder`, AX.25 FCS, channel probe |
| `fathomdigital-server` | JSON messages, `Session`, loopback `BindAddr` |
| `fathomdigital-wasm` | Catalog plus one waterfall column for the page |
| `fathomdigital-cli` | `version` and `modes` |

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

`samples_for` picks a power-of-two capacity from a sample rate and a latency. 48 kHz and 100 ms is 8192 samples. The device backend (PipeWire, PulseAudio, JACK, ALSA, Core Audio, WASAPI) is not linked yet. It will call the two audio-thread methods and nothing else.

A later waterfall path is a third SPSC of slot indices (`SpscRing<u16>`) into a fixed pool of `WaterfallFrame` buffers. The frame itself is not `Copy`, so it does not go in the sample ring. The DSP thread fills a free slot and pushes the index. The UI thread pops the index, uploads that column, and returns the index to the free ring. That keeps the GPU upload off the audio callback and keeps the column buffers recycled.

## Lock-free ring

`SpscRing<T: Copy>` is a power-of-two buffer. The producer loads `read` with acquire, writes only into the free prefix, then stores `write` with release. The consumer loads `write` with acquire, reads only that prefix, then stores `read` with release. Indices are free-running `usize` counters, so the full capacity is usable: full means `write - read == capacity`.

`Sync` is implemented only for `T: Copy + Send`, and only under that single-producer, single-consumer rule. A third thread may load `len` for a meter. It must not push or pop.

`SpscRing<f32>` implements `AudioRingBuffer`, which is the trait the rest of the workspace codes against.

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
- `InTree` — a codec in this workspace. Only the channel probe uses it today, and the probe is not in the catalog.

`ModeDecoder::push_samples` appends to a caller-owned `Vec<DecodeEvent>`. `ModeEncoder::encode` appends to a caller-owned sample buffer and leaves that buffer unchanged on error.

`open_decoder` is the catalog's answer until a codec exists: `NotImplemented`, `ModemOnly`, or `ExternalOnly`. The probe is constructed with `probe_decoder` / `probe_encoder` so tests can run the whole path without pretending FT8 works.

The probe is 160 samples at 8 kHz (20 ms). A `1` is a 1 kHz tone at amplitude 0.5. A `0` is silence. The decoder assumes the block is aligned, which is enough to prove the ring, the session, and the traits. Clock recovery is per mode and is not this type.

`ax25_fcs` is the ISO-HDLC CRC used by AX.25, little-endian on the wire. A frame that already carries its FCS checks as `0x0F47`.

Nominal bandwidths in the catalog are waterfall placeholders. The roadmap says when a real tone table replaces them.

## FEC

`fathomdigital-fec` is the small, specified math that more than one mode will share.

- CRC-16/ISO-HDLC, the AX.25 frame check. The check value for `"123456789"` is `0x906E`.
- Rate-1/2, constraint length 7, generators `0o171` and `0o133`, with a 6-bit zero tail and a hard-decision Viterbi decoder. A hand-computed vector locks the generators. Soft metrics arrive with the first mode that needs them.

Nothing here is copied from a modem source tree. The polynomials and the CRC parameters are published constants.

## Waterfall

The column type is `WaterfallFrame`: one `u8` per positive FFT bin, plus `db_min`, `db_max`, the sample rate, and hertz per bin. `quantize_db` maps the dB span onto 0..=255. A flat or invalid span stores zeros so the display stays dark.

The GPU contract, shared with FathomCW, FathomModem, and FathomLogger, is in [shared-ui-spec.md](shared-ui-spec.md). Short version:

- WebGPU is the primary renderer. WebGL2 is the fallback. A software GL driver (llvmpipe, swiftshader, and the other well-known software rasterizers) is refused, and the CPU path draws the column instead.
- History is a ring texture. A new spectrum line is one row upload. Scrolling is a head index. Changing the palette uploads 256 texels, not the history.
- The shader samples with nearest filtering. The canvas backing store is CSS pixels times `devicePixelRatio`, so the column stays crisp.
- Passbands and decode markers are `PassbandOverlay` data drawn in a vector layer above the texture, not burned into the spectrogram.
- The display refreshes at 60–120 fps. New rows arrive at the FFT hop rate, which is slower. A frame with no new row still redraws, so overlays and resizes stay smooth. A late paint is dropped. Audio is not.

`fathomdigital-wasm::waterfall_column` is the allocating JS-shaped helper: plan, power, dB, quantize. The native hot path keeps the `Spectrum` and writes into a recycled frame.

## Rig, FathomModem, and TNCs

`Cat` reads and sets the dial and the emission, and it is the only PTT surface. `MemoryRig` starts at 14.074 MHz, USB, PTT released. `Session` stores a requested dial and does not call `set_ptt`. A future transmit path keys the radio only after the operator starts that transmission, and it drops PTT when the playback buffer has been sent.

`ModemEndpoint` is raw TCP, not HTTP. FathomModem listens on four consecutive ports from a base. The default base is 8300 on `127.0.0.1`: command `8300`, data `8301`, KISS `8302`, and the native JSON API `8303` (one JSON object per line). `ModemEndpoint::parse` takes `host:port` of that API (`127.0.0.1:8303` or `localhost:8303`) and fills the three ports below it. An `http://` origin is rejected. Any host other than loopback is rejected. A LAN modem is an explicit later opt-in, matching the session bind. This crate does not open the sockets.

`TncEndpoint` is `host:port` plus a `TncKind`: KISS, AGWPE, VARA, PACTOR, CLOVER, or G-TOR. Non-loopback addresses need `allow_lan`. The documented KISS default is `127.0.0.1:8302`, the same socket as `ModemEndpoint::loopback().kiss`. Port 8300 is FathomModem's command port. This crate does not open the socket.

Dial frequency zero is an error. There is no upper cap in the type: the radio, not this crate, decides which band it can tune.

## Session

`BindAddr` defaults to `127.0.0.1:7422`. `parse` rejects `0.0.0.0` and other non-loopback addresses unless `allow_lan` is set. No socket is opened. `fathomdigital-server status` prints the bind and the catalog size and exits. `fathomdigital-server serve` exits with status 2 until the audio runtime exists, so a half-wired process cannot sit on the port.

`ClientMessage` is `list_modes`, `select`, `set_dial`, and `transmit_text`. There is no PTT message. `transmit_text` encodes with an installed in-tree encoder whose id is selected, or it returns an error and leaves the playback buffer empty. Selecting FT8 today is the error path: the catalog knows the mode, and there is no encoder.

JSON uses an internally tagged `type` field in snake_case, which is the shape the React client will speak.

## WASM and the command line

`fathomdigital-wasm` is an `rlib` so the host test run covers it. The `cdylib` and wasm-bindgen exports arrive with the Tauri shell, wrapping `mode_catalog` and `waterfall_column`.

`fathomdigital` (the CLI crate) prints the version or the catalog. It has no transmit command.

## Desktop shell

When the shell lands it follows [shared-ui-spec.md](shared-ui-spec.md) and FathomCW's stack: Tauri v2, a 1280×820 resizable window, React 19, TypeScript, Vite 8, Tailwind CSS v4, IBM Plex Sans and IBM Plex Mono, Radix UI, Lucide, and oxlint. The dev server port is 43118 so it can run next to FathomCW on 43117, FathomModem on 43119, and FathomLogger on 43120. The window identifier is `radio.fathom.digital`. Themes are System, Deep (`data-theme="deep"`), Night, and Daylight.

The shell is excluded from `cargo test --workspace` the same way FathomCW excludes `src-tauri`, because it links a system webview.

## What this scaffold implements

Implemented and tested: the traits, the catalog metadata, the SPSC ring and the audio-thread drop policy, the FFT and Goertzel, the worker pool, the CRC and the K=7 code, the AX.25 FCS helper, the probe round-trip through a ring into a session, loopback policy for the bind, the modem, and the TNC, and the CLI listing.

Not implemented: sound-card backends, the GPU renderer, CAT transports, every amateur codec in the catalog, the Winlink session state machine, and the Tauri window. Those are sequenced in [modes-roadmap.md](modes-roadmap.md).
