# Digital operating coverage

[Roadmap](roadmap.md) · [Suite checklist](https://github.com/fathomradio/fathom/issues/46) · [Related work](https://github.com/fathomradio/fathomdigital/issues/16)

Extend the [mode plan](modes-roadmap.md) with operator workflows, test signals, submodes and recording. Use independent specifications and locally generated vectors. The shared station owns devices. CW owns Morse and SDR owns broadcast reception. Continue offline when Logger is absent. Recordings and test signals cannot reach a live transmitter.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

## External decoders and local sessions

- [ ] **D001** Accept multiple named decoder sessions via UDP, including configured multicast through the gateway. Track heartbeat, band, mode, decode status and missing message types per source.
- [ ] **D002** Import ADIF broadcasts as recoverable logging events. Suppress stale spots and duplicate forwarding. Separate decoder, logging and forwarding ports.
- [ ] **D003** Send an explicit reply to the originating capable instance. Respect CQ and closing-message policy, transmit-frequency constraints, unsupported clients and current station authorization.
- [ ] **D004** Offer generate-only call and grid preparation, clearing on CQ, optional halt of other authorized transmitters and following the transmitting instance. Selecting a spot cannot key.

## Decoder workspace and spectrum

- [ ] **D005** Run decoding in the background with the window closed when enabled. Show active input, decoder status, UTC, period progress, levels, clear, settings, test signals, mode and frequency selection. Progress: the desktop window shows the input, decoder status, UTC, level, clear, settings, test signals and mode. For FT8 and FT4 it also shows the period that runs and how far it is. Open: decoding with the window closed and frequency selection.
- [ ] **D006** Link waterfall, scale, tuning bar and decoded rows on hover. Pin and release signals, lock tuning, delete stale rows, copy text and preserve ongoing streams. Progress: pointing at a signal on the waterfall or at its text marks both. A click reads only that signal. Rows can be copied and cleared, and those of signals that are gone can be removed. The pointer's place shows on the scale and as a line on the waterfall. A signal can be pinned, so only its text shows while the others are still read. **Lock** keeps clicks on the waterfall from moving the chosen place or mode. Open: a check with a real band.
- [ ] **D007** Simulate each decoder with labeled local test signals. Isolate test output from logs, radio actions, spots and alerts. Support playback and live-input restoration. Progress: the window has local test signals for PSK31 and RTTY that are named as test signals and reach nothing else. FT8, FT4, NAVTEX and POCSAG have test signals too. A recording plays in place of the live input, which comes back at the end, and sending is off meanwhile. Open: test signals for each PSK and RTTY speed, packet and SITOR-B.
- [ ] **D008** Detect candidate modes and speeds, mark clickable RSID identifiers and replay buffered signal starts when switching. Report unsupported and ambiguous identifications.
- [ ] **D009** Meter input level and clipping. Separate software and available hardware gain. Set shared and per-mode input, output and VFO, and retain overrides through device changes. Progress: the window shows the peak level and warns when the input clips. Open: gain and settings for each mode.
- [ ] **D010** Allow independent frequency and mode following. Use on-air or audio scales, direct tuning, waterfall context tuning and clickable scope with hover details.
- [ ] **D011** Show scope width, band plan shading, selected or all modes, out-of-band shading and missing-scope setup instructions. Keep local waterfall usable without the scope.
- [ ] **D012** Offer evenly stepped waterfall speed from 0.1× to 4×, rendering styles, palette, level, resolution, sharp pixels, bandpass and out-of-band controls. Do not pass menu clicks through to tuning. Progress: speeds from 0.1× to 4×, the darkest level, the span from dark to bright, colors, and sharp or soft edges. Tested with made-up lines and in the preview. Open: resolution, bandpass and out-of-band controls.
- [x] **D013** Edit frequency plans by mode and band, rig mode, region and note. Enforce one main frequency per band and mode, support add and delete, mark local edits and restore defaults. Done: **Frequency** in the window edits them, and they are kept on the computer. A new main frequency takes the place of the one before it on that band, for that mode and region. Checked with tests, a simulated radio and the preview. The usual frequencies are habits, not a license.
- [ ] **D014** Accept audio, named network streams, SDR I/Q and IF sources. Publish selected decodes to maps and rosters, create mode-aware drafts and follow supervised pass changes. Progress: `listen` decodes a sound device or a receive stream from FathomSDR. FT8 and FT4 messages go to the station, and so to rosters, maps and alerts, when that is turned on. Open: the other modes, drafts and passes.

## Weak signals and keyboard modes

- [ ] **D015** Independently decode FT4 at 7.5 seconds and FT8 at 15 seconds. Group by UTC slot with calibrated dB, DT, hertz and message. Test crowded periods above 50 messages and weak limits of −21 and −25 dB respectively. Progress: both decode on the command line, live or from a file, and in the window, grouped by period with UTC, dB, DT, hertz and text. 60 FT8 signals in one period are read. In simulated noise half are read at −21.3 dB (FT8) and −17.5 dB (FT4). Open: the weak limits named here, which need what is already known of a contact, signals from another program and off-air recordings.
- [ ] **D016** Extend suitable wideband inputs to 9 kHz above the dial. Deduplicate overlapping windows and test clock offsets, frequency accuracy and high Doppler.
- [ ] **D017** Provide fast and deep FT8 decoding, iterative subtraction, early results and a movable 50 Hz focus region. Compare misses and CPU at each depth. Progress: fast, normal and deep, with subtraction. Open: early results, the focus region and a comparison on real bands.
- [ ] **D018** Adjust FT4 and FT8 period skew visually without changing the system clock. Indicate skew, restore normal timing on retune and mark clear even, odd or shared slots. Progress: the window says how far off the signals are when the median start is 0.8 s or more early or late. One click follows the signals, or the correction is moved by 0.1 s. It counts for receiving and for the period to send in, is never written to the system clock, ends with the window and goes back to normal when the receiver is retuned. A line says whether the place to send at was clear or in use in the last even and odd period. Open: a check on the air.
- [ ] **D019** Feed internal FT decodes through a separately selectable instance to roster, map and alerts. Disallow unsupported automatic replies. Progress: the window gives its messages to the station under its own name, and the logger shows them beside those of other programs. The station refuses to fill in a reply from outside, and nothing is answered by itself. Checked with a simulated radio. Open: a second instance and a check on the air.
- [ ] **D020** Decode two-minute WSPR periods in the 1350–1650 Hz window. Show drift, power, distance, call, grid, timing and signal. Retain the latest per call and band.
- [ ] **D021** Decode simultaneous DominoEX and THOR signals at 4, 5, 8, 11, 16 and 22, including all-speed search, identification, tuning, CQ markers and contact drafts.
- [ ] **D022** Render Feld-Hell as readable strips with signal selection, tuning and saved frequency presets.
- [ ] **D023** Detect and decode parallel MFSK16 and MFSK32 signals with text, confidence, identification and recovery after audio gaps.
- [ ] **D024** Decode Olivia and Contestia at 4/250, 8/250, 8/500, 16/500, 16/1000 and 32/1000. Mark the chosen passband, select a signal and prepare logging.
- [ ] **D025** Decode multiple PSK31, PSK63, PSK125 and QPSK31 signals with per-signal frequency, dB, baud, CQ emphasis and signal selection. Progress: `decode --find psk` and `listen --find psk` read up to 32 signals at once and show the mode, frequency and dB of each, with CQ lines marked. `--mode` and `--center` select one. The desktop window shows the same signals with their text and selects one by a click. Checked on synthetic signals. Open: off-air recordings and a longer check in the desktop app.
- [ ] **D026** Detect parallel RTTY signals at 45.45, 50 and 75 baud with 170, 425 and 850 Hz shifts. Suppress startup garbage and show detected parameters. Progress: all of it is in `decode --find` and `listen --find`, checked on synthetic signals. Open: off-air recordings.

## Packet and satellite data

- [ ] **D027** Decode AX.25 audio including 1200 baud AFSK and 300 baud HF packet. Show UTC, modulation, rate, addresses, path, payload and raw frame detail. Progress: `packet` decodes both speeds from audio and shows addresses, path and payload. `--detail` adds UTC, modulation, rate and the raw frame. Checked on synthetic signals. Open: off-air recordings.
- [ ] **D028** Decode satellite FSK at 1200, 2400, 4800, 9600 and 19200 baud with suitable input rates. Cover BPSK 1200, 2400 and 9600 with and without G3RUH scrambling.
- [ ] **D029** Tolerate residual Doppler, widen the 9600 baud channel from ±5 to ±6.5 kHz for tracked wide inputs, distinguish packet from telemetry and restore the previous decoder after tracking.
- [ ] **D030** Decode APRS positions, symbols, objects, messages, status, motion, weather and telemetry. Publish timestamped observations with original precision to the shared map. Progress: all of these are read, checked against the examples of the APRS reference 1.2 draft. The window lists the stations on an offline map with range, bearing, track, weather and telemetry, from packet audio or a KISS TNC, and gives positions with their time and precision to the station when the operator turns that on. Most symbols are drawn as pictures, and stations of the last 24 hours are kept on the computer. Open: a check on the air (#57).
- [ ] **D031** Decode FUNcube BPSK 1200 telemetry, AX.100 modes 5 and 6 at 1200–9600 baud and GENESIS 200 and 800 bps telemetry, BBS and picture packets.
- [ ] **D032** Show raw frame bytes, satellite, type, time and baud. Reassemble partial SSDV images with missing counts, copy, JPEG save and delete.

## Pictures, charts and maritime reception

- [ ] **D033** Receive Martin 1/2, Scottie 1/2/DX, Robot 36/72 and PD 90/120/180. Detect VIS, support starts without VIS, tolerate ±1 kHz and clock drift and mark sync, black and white tones.
- [ ] **D034** Render pictures progressively, retain the newest twelve, navigate by keyboard, display mode, UTC, band, frequency and completeness and allow saving, copying and deleting.
- [ ] **D035** Provide sharpening, noise reduction, smoothing, automatic contrast, equalization, lightening, darkening and inversion with access to the original.
- [ ] **D036** Prepare SSTV CQ, reply, report and sign-off stages. Choose card, counterpart, report, mode, VFO, output, power and keying method. Preview and simulate reception without RF.
- [ ] **D037** Require operator authorization, compatible output and exclusive station ownership for picture sends. Limit the 1900 Hz tune tone to 30 seconds and stop on cancel, mode change, lease loss or exit.
- [ ] **D038** Configure interval, end condition, card, message and ordered image rotation with refresh, removal, immediate stop and safe local simulation. Validate identification, frequency and device readiness.
- [ ] **D039** **Policy review.** Repeated unattended SSTV beacon transmission would require an explicit revision of the no-beacon policy and a separate safety review. Keep RF disabled for scheduled playback until resolved.
- [ ] **D040** Edit reusable stage-specific cards with live preview, background, pan, zoom, ordered text and image layers, fonts, alignment, outlines, previous reception and proportional sizing across modes.
- [ ] **D041** Substitute station, counterpart, report, grid, band, frequency, mode, UTC date and time fields. Show placeholders in the editor and omit empty values in finished output.
- [ ] **D042** Detect weather fax (WEFAX) start and stop tones or phasing lines. Allow mid-chart manual start and stop, 60/90/120/240 lines per minute, IOC 288 and 576, fade recovery and accurate end trimming.
- [ ] **D043** Preview, browse, copy, save, locate, delete and print charts with UTC and source metadata. Realign wrapped edges and crop margins for new or saved charts.
- [ ] **D044** Schedule weather fax from a station and chart catalog. Rank paths using local grid, time, frequency and propagation estimates, fall back to next chart, skip failed sources and stop on manual tuning.
- [ ] **D045** Decode NAVTEX maritime safety text on 490 kHz, 518 kHz and HF. Delimit messages, show station, subject, number, UTC, channel, error fraction, in-progress and incomplete state, deduplicate clean copies and save named text files. Progress: audio from any of these frequencies is read. Messages show station, subject, number, UTC, share lost and whether they are still coming or incomplete. A repeat is marked only when it says the same as a clean copy. The command line saves named files. Open: the radio frequency with each message, names for subject letters after D, saving from the page, and signals off the air.
- [ ] **D046** Decode WWV and WWVH pulses and time codes, show lock and offset quality, scan 2.5, 5, 10, 15, 20 and 25 MHz where available, rank results and restore the dial on failure.

## Recordings and resilience

- [ ] **D047** Record manually or for a followed pass, including hidden-window operation. Select destination and WebM/Opus or WAV, warn on capacity, roll WAV at 4 GB and separate manual limits from pass end. Progress: the window records to a WAV file the operator names, up to a chosen length, and starts another file at 2 GB. Lost audio becomes silence, so times stay right, and a file can be read after a crash. Open: followed passes, a warning before the disk is full and Opus.
- [ ] **D048** Classify noise-only FM pass files in the background. Allow keep, move and explicitly enabled deletion, preserve weak content and label recordings by satellite and rise UTC.
- [ ] **D049** Measure CPU, memory and dropped frames per mode and under concurrent load. Test repeated reconnect, input replacement, silence, heavy noise, changing search limits and menu interaction over a live waterfall.

## Decoder detail and error handling

- [ ] **D050** Retain the active mode, offer UTC guides every 10, 15, 30 or 60 seconds or off, default to locked tuning, and allow 1, 10 or 100 Hz stepping only outside automatic tracking. Progress: the mode is kept, UTC lines come every 10, 15, 30 or 60 seconds or not at all, and the chosen place moves by 1, 10 or 100 Hz unless it is locked. The radio's dial moves by the same steps. Open: a lock that is on at first.
- [ ] **D051** Keep a matching dial when changing mode, otherwise choose the main in-band or closest preset. Clear removed VFOs and avoid silently routing to a replacement. Progress: after a change of mode the window offers the band's main frequency, or else the closest one, and nothing when the dial is on one of the mode's frequencies already. It tunes only on a press. Open: more than one VFO.
- [ ] **D052** Mark early, subtracted, combined, ordered-statistics and a priori FT8 decodes. Explain confidence, highlight the last two slots and merge late messages into their original period.
- [ ] **D053** Set manual recording limits per format, preserve continuity across same-input mode changes and safely finalize on source change. Give pass recording priority and never restart a manual recording silently.
- [ ] **D054** Offer stepwise undo, original restoration and configurable automatic saving. Autofill empty name and location fields from authorized lookups, reset QSO stage and carry image time into logging.
- [ ] **D055** Offer independent automatic alignment and cropping, original-preserving undo, a missed-chart backoff and schedule recalculation on home-grid changes.
- [ ] **D056** Distinguish 1000 and 1200 Hz ticks. Report UTC, day of year, DUT1, leap and daylight flags, per-station strength, clock uncertainty and audio delay. Require repeated readings before accepting changed flags.

## Acceptance exercise

Replay two instances and a local decoder with duplicate messages, clock skew and a mid-stream input change. Verify timestamps, slot grouping, source attribution and one draft. For each mode compare a clean and impaired vector. Prove that simulated pictures, expired authorization and scheduled playback produce no radio output.
