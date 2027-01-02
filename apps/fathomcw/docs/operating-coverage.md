# CW reception coverage

[Roadmap](ROADMAP.md) · [Suite index](https://github.com/fathomradio/fathom/issues/26) · [Related work](https://github.com/fathomradio/fathomcw/issues/144)

Extend the existing skimmer, replay and map work. Keep Morse in the CW core. Digital may request a decoder or receive results through the shared station. Preserve UTC, radio dial and evidence. Practice and replay never create live reports.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

## Where the open rows stand

Sorted on 2026-12-25. The rows below have the details.

| State | Rows | Count |
| --- | --- | ---: |
| Done | C002 | 1 |
| Built, waits for a check with real equipment or services ([#125](https://github.com/fathomradio/fathomcw/issues/125)) | C001, C003, C004, C005 | 4 |

## CW reception

- [ ] **C001** Decode concurrent Morse signals with per-row on-air or audio frequency, relative dB, WPM, corrected text, CQ and callsign emphasis. Allow background operation with a shared device or named receiver. Progress: each row shows the frequency on the air and in the audio, dB, WPM, CQ and the call, with doubtful words faint. A listener runs without a page, from a sound device, rtl_tcp, a receiver through SoapySDR ([#263](https://github.com/fathomradio/fathomcw/issues/263)), a KiwiSDR on the network ([#272](https://github.com/fathomradio/fathomcw/issues/272)) or a named I/Q stream. Open: a run with a real receiver.
- [x] **C002** Link signal and text on hover. Preserve pinned rows and marks, unpin, copy or delete, and recreate a row when the signal resumes. Tested in Chromium with a listener whose signals stopped and came back, and in `pins.test.ts` for retunes. Limits: pins are not kept when the page closes; Firefox, Safari and the desktop window were not tried.
- [ ] **C003** Correct earlier text as timing is learned. Test deep fading, variable spacing, adjacent carriers, common exchanges and partial calls without creating phantom characters during pauses. Progress: copy through a fade of 75% at 0.6 Hz is nearly clean, and the wider sweep's errors fell from 17% to 4.3% (`bench/decoder.md`). A call sent twice is put together from both sendings when a deep fade breaks each of them. The carrier's phase is followed from mark to mark, which copies 95% instead of 72% of calls sent twice at -4 dB. An uneven straight key is split at the clear holes between its own lengths, and all 16 made-up hands in the bench are copied. A fade that takes longer than a call is followed through its trough. A station 10 to 70 Hz from a louder one is read once the louder one is taken away. Letters that receiver noise makes in the pauses between overs are left out: on recorded contest audio two thirds of the words made only of dits went, with the same calls found. What a fade of 90% puts below the noise cannot be read. Open: real signals ([#125](https://github.com/fathomradio/fathomcw/issues/125)).
- [ ] **C004** Provide multiple simulated stations and editable frequency choices. Feed confirmed live calls to the map and reviewed contact drafts, keeping playback unkeyed and unpublished. Progress: FathomLogger places a confirmed call on its map by the grid from an earlier contact and opens it as a draft. Recordings and practice publish nothing. `fathom generate --station HZ:WPM:TEXT` makes a recording with up to 20 stations, each on its own frequency and speed. Open: a live receiver with real calls.

## Operating presets

- [ ] **C005** Supply low-power calling presets from 160 through 10 meters plus 60, 6 and 2 meters. Switch to CW decoding for a tracked beacon while keeping receiver offset and mode under station control. Progress: the presets in **Settings › Bookmarks** cover every band named here and include NCDXF beacon frequencies. They tune the way a bookmark does, so the radio's mode and offset stay. 60, 6 and 2 m say that no low-power frequency is agreed. **Follow** tunes from band to band with one NCDXF/IARU beacon, by the published schedule, until the operator tunes, sends or stops it. Open: a real radio.

## Acceptance exercise

Mix two carriers with drifting pitch, fading and changing speed. Pin the weaker row, retune, replay the missed interval and compare corrected text and timing. Verify one live observation, no replay duplicate and no keying.
