# CW reception coverage

[Roadmap](ROADMAP.md) · [Suite checklist](https://github.com/fathomradio/fathom/issues/46) · [Related work](https://github.com/fathomradio/fathomcw/issues/144)

Extend the existing skimmer, replay and map work. Keep Morse in the CW core. Digital may request a decoder or receive results through the shared station. Preserve UTC, radio dial and evidence. Practice and replay never create live reports.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

## CW reception

- [ ] **C001** Decode concurrent Morse signals with per-row on-air or audio frequency, relative dB, WPM, corrected text, CQ and callsign emphasis. Allow background operation with a shared device or named receiver.
- [ ] **C002** Link signal and text on hover. Preserve pinned rows and marks, unpin, copy or delete, and recreate a row when the signal resumes.
- [ ] **C003** Correct earlier text as timing is learned. Test deep fading, variable spacing, adjacent carriers, common exchanges and partial calls without creating phantom characters during pauses.
- [ ] **C004** Provide multiple simulated stations and editable frequency choices. Feed confirmed live calls to the map and reviewed contact drafts, keeping playback unkeyed and unpublished.

## Operating presets

- [ ] **C005** Supply low-power calling presets from 160 through 10 meters plus 60, 6 and 2 meters. Switch to CW decoding for a tracked beacon while keeping receiver offset and mode under station control.

## Acceptance exercise

Mix two carriers with drifting pitch, fading and changing speed. Pin the weaker row, retune, replay the missed interval and compare corrected text and timing. Verify one live observation, no replay duplicate and no keying.
