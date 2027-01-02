# Satellite operation coverage

[Roadmap](roadmap.md) · [Suite index](https://github.com/fathomradio/fathom/issues/26) · [Related work](https://github.com/fathomradio/fathomsatellite/issues/4)

Extend stages 2–4 from offline prediction through display and supervised operation. Satellite publishes predictions and requests tracking. Only the station may move equipment. Manual overrides, stale data and device loss stop following. A reconnect never rearms control.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

## Where the open rows stand

Sorted on 2026-12-24. The rows below have the details.

| State | Rows | Count |
| --- | --- | ---: |
| Done | S001, S002, S003, S004, S005, S006, S007, S008, S009, S010, S016, S017, S019, S021, S022 | 15 |
| Built, waits for a check with real equipment or services ([#50](https://github.com/fathomradio/fathomsatellite/issues/50)) | S011, S012, S013, S014, S015, S018, S020 | 7 |

## Catalog and orbit sources

- [x] **S001** Maintain a searchable satellite list by name and catalog number. Filter by FM, linear, digital, SSTV, uplink availability, rig coverage and upcoming rise. Add, remove, clear or edit entries. The coverage is what the operator types, not read from a radio.
- [x] **S002** Merge amateur orbital elements and active transmitter data, with opt-in daily refresh, dated counts, manual overrides, source priorities and fallback for new satellites. Done: elements from several lists are merged with active transmitter data. Daily refresh is off until turned on, each list shows its dates and counts, the operator's own elements can come first, and a fallback list fills in satellites that the others lack. Real requests to CelesTrak, AMSAT and SatNOGS DB worked on 2026-12-23 UTC. CelesTrak gave 97 satellites, three with six-digit catalog numbers, and the page lists their passes. Limit: checked on Linux only, and a list is a day old at most only while the app runs.
- [x] **S003** Import local files, remote URLs, pasted elements and manually edited records. Validate elements, enable or remove each source, show age and retain offline copies.

## Tracking and shared passes

- [x] **S004** Select previous or next spacecraft and show rise, set, countdown, maximum elevation, azimuth, range, range rate, ground distance, altitude, velocity, heading, footprint and Doppler.
- [x] **S005** Provide sky, elevation-profile, horizon and Earth views, configurable panel visibility, selected and hovered footprints, time-directed ground tracks, line style, color and opacity.
- [x] **S006** Plot a 24-hour timeline with elevation-scaled bars, visible passes, acquisition and loss azimuths, duration, overlap and click selection. Export calendars with thresholded reminders. Checked with khal and with the ical.js parser. Not opened in a phone calendar.
- [x] **S007** Announce upcoming passes, mutual windows and rise direction by text or speech. Set lead time, minimum peak elevation, mute and editable name, time, angle and direction templates. Heard with a speech engine on Linux. Not on Windows, macOS or a phone.
- [x] **S008** Manage active sked partners with call, locator, height, minimum elevation and notes. Copy own details and paste multiple lines with unit conversion and update-by-call. Checked with fictional stations.
- [x] **S009** Compute simultaneous visibility, enforce both elevation limits and minimum shared duration, flag impossible pairings and show shared windows on map, timeline and panel.
- [x] **S010** Auto-select next pass, prioritize mutual passes or select only mutual passes. Respect minimum elevation, manual selection through loss of signal, sticky mode and last transmitter preference.

## Supervised following and logging

- [ ] **S011** Inspect active transmitters, uplink and downlink ranges, mode, tones and computed shifts. Choose automatically by supported bands or assign each VFO manually. Progress: the transmitters of a satellite show their ranges, mode, a tone named in the description, and where to listen and send right now. One the radio covers is chosen by itself until the operator chooses another. The station listens on the selected VFO and sends on the one named with `--uplink-vfo`. Behind a [frequency converter](../README.md#use-a-frequency-converter) the radio gets its own frequencies, receiving and transmitting. Open: real equipment ([#50](https://github.com/fathomradio/fathomsatellite/issues/50)).
- [ ] **S012** Correct both Doppler directions, link VFOs for linear or inverted transponders, retain manual offsets, recenter and disengage on an intentional band change. Progress: under the station's lease the receiver follows the downlink and, when chosen, the transmit side follows the uplink. In a linear transponder the uplink goes along when the operator turns the dial, the other way in an inverting one. What the operator turns the transmit dial by is kept, **Recenter** goes back, and a dial that leaves the allowed band ends it. Open: real equipment ([#50](https://github.com/fathomradio/fathomsatellite/issues/50)).
- [ ] **S013** Configure split and uplink tone on the intended VFO only. Support duplex satellite mode where available, restore prior state and avoid unsafe swaps while keyed. Progress: split, mode and tone are set on the uplink's VFO only, which must not be the receiving one, and the radio gets back what it had, also when the app or the station stops. Nothing is changed while the radio says that it transmits. A radio's own satellite mode is left as the operator set it. Open: real equipment ([#50](https://github.com/fathomradio/fathomsatellite/issues/50)).
- [ ] **S014** Account for tuning latency with a half-second prediction, 1 kHz FM correction steps on the IC-9700, USB for FT modes and a 600 Hz CW beacon listening offset. Progress: both dials are set for half a second ahead. FM goes in whole kilohertz on every radio. FT8 and FT4 use upper sideband, and a CW beacon in a sideband mode is heard as a tone of 600 Hz. Open: real equipment ([#50](https://github.com/fathomradio/fathomsatellite/issues/50)).
- [ ] **S015** Coordinate permitted rotor following, receiver mode, decoder selection and receive-only pass recording at acquisition and loss. Distinguish packet BPSK from telemetry and keep uplink audio out. Progress: the antenna and the receiver's mode follow a pass that the operator allowed. What is received can be recorded from the rise until following ends, from a sound input or a receive stream, with silence while the station transmits. A transmitter shows what reads it, and BPSK is named as packet or telemetry only when its description says which. That is written beside the recording. FathomDigital is told which mode reads the downlink from the rise until following ends, and changes to it and back when its operator turned that on. A key pressed at the radio silences the recording too, when the station may ask the radio. Recorded passes went through the recorder whole on 2026-12-30, with a simulated radio. Open: real equipment and a live pass ([#50](https://github.com/fathomradio/fathomsatellite/issues/50)).
- [x] **S016** Propose satellite propagation and name in a contact during an active pass. Preserve existing values and enable satellite filtering and review in Logger. Checked with made-up contacts and with satellites that were up at the time. No contact has been made through one.

## Tracking details

- [x] **S017** Animate labeled spacecraft, shadow and selected state, corrected transmitter hover cards, past and future path styles, ten-minute annotations and partner markers.
- [ ] **S018** Watch local element files, support manual and authenticated URL refresh, show counts and errors, prioritize operator overrides and use the secondary catalog last. Progress: watched files are read again when they change. Lists are refreshed by hand, also from an address with a login, and show counts and errors. The operator's own elements can come first and the secondary catalog comes last. Open: a real site that needs a login.
- [x] **S019** Provide a test announcement through the event log, speech and authorized push channels. Apply mute and offline policy to upcoming, rise and mutual-pass alerts. The push channel is any address that takes plain text over HTTPS. Checked against a made-up service on this computer.
- [ ] **S020** Support supervised one-time uplink synchronization for single-address CAT radios. Set tone and split while unkeyed, return to receive, clear split on release and honor voice versus data selection. Progress: the uplink can be set once and again with **Recenter**, instead of all the time. The tone needs a moment on the other VFO, which happens only while the radio receives and always ends on the receiving one. Voice and data modes are separate choices. Open: real equipment ([#50](https://github.com/fathomradio/fathomsatellite/issues/50)).

## Pass workspace

- [x] **S021** Feature, hide, order, reset and recolor telemetry rows. Distinguish daylight at home, satellite eclipse and optical visibility with configurable twilight. The sun and the eclipses agree with Skyfield and DE421. No pass has been watched by eye.
- [x] **S022** Separate receivable and workable candidates using known rig ranges. Include satellites rising in the next hour or above the horizon for five more minutes, count down and allow bulk tracking. Warn when range information is incomplete. The ranges are what the operator types, and the data is the published list.

## Acceptance exercise

Load conflicting orbital sources and two partner grids. Compare common visibility against fixed times. Select a pass manually during automatic tracking, change band and disconnect the simulated rotor. Check the override wins, recording closes, no automatic rearm occurs and Logger receives one reviewed draft.
