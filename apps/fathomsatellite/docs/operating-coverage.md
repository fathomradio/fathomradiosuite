# Satellite operation coverage

[Roadmap](roadmap.md) · [Suite checklist](https://github.com/fathomradio/fathom/issues/46) · [Related work](https://github.com/fathomradio/fathomsatellite/issues/4)

Extend stages 2–4 from offline prediction through display and supervised operation. Satellite publishes predictions and requests tracking. Only the station may move equipment. Manual overrides, stale data and device loss stop following. A reconnect never rearms control.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

## Catalog and orbit sources

- [ ] **S001** Maintain a searchable satellite list by name and catalog number. Filter by FM, linear, digital, SSTV, uplink availability, rig coverage and upcoming rise. Add, remove, clear or edit entries. Progress: satellites are found by name or number, filtered by FM, linear, digital, SSTV, CW, uplink and the receive ranges the operator types, and listed by next rise. Favourites are added, removed and cleared, and the elements of a satellite can be edited. Open: taking the coverage from the connected radio.
- [ ] **S002** Merge amateur orbital elements and active transmitter data, with opt-in daily refresh, dated counts, manual overrides, source priorities and fallback for new satellites. Progress: elements from several lists are merged with active transmitter data. Daily refresh is off until turned on, each list shows its dates and counts, the operator's own elements can come first, and a fallback list fills in satellites that the others lack. Real requests to AMSAT and SatNOGS DB work. Open: a real request to CelesTrak.
- [x] **S003** Import local files, remote URLs, pasted elements and manually edited records. Validate elements, enable or remove each source, show age and retain offline copies.

## Tracking and shared passes

- [ ] **S004** Select previous or next spacecraft and show rise, set, countdown, maximum elevation, azimuth, range, range rate, ground distance, altitude, velocity, heading, footprint and Doppler. Progress: the app view steps between the satellites that have a pass and shows all of these, with Doppler for a downlink the operator enters. Open: a satellite without a coming pass.
- [ ] **S005** Provide sky, elevation-profile, horizon and Earth views, configurable panel visibility, selected and hovered footprints, time-directed ground tracks, line style, color and opacity. Progress: the app view has the sky chart, elevation through the pass, the map with coverage and ground track, and a horizon chart. Each can be switched off. Open: hovered footprints and line styles.
- [ ] **S006** Plot a 24-hour timeline with elevation-scaled bars, visible passes, acquisition and loss azimuths, duration, overlap and click selection. Export calendars with thresholded reminders. Progress: a timeline of the next 24 hours has bars as tall as the peak, on separate rows where passes overlap, with directions and length on hover. Coming passes can be saved as an iCalendar file that reminds only for high ones. Passes that may be seen by eye are marked in the list and on the timeline. Open: a check in calendar programs.
- [ ] **S007** Announce upcoming passes, mutual windows and rise direction by text or speech. Set lead time, minimum peak elevation, mute and editable name, time, angle and direction templates. Progress: the app view announces a pass ahead of time, as it rises, when a partner has it too, and when it has set, on the page or aloud with a voice on this device. Lead, lowest peak, silence and the wording are the operator's. The CLI `watch` prints the same events without partners. Open: an early announcement of a shared window, and hearing it on real devices.
- [ ] **S008** Manage active sked partners with call, locator, height, minimum elevation and notes. Copy own details and paste multiple lines with unit conversion and update-by-call. Progress: partners with call, locator, height, lowest elevation and notes can be pasted as lines, with feet or metres, updated by call, switched off and removed. The operator's own details copy as such a line. Checked with fictional stations. Open: use with real partners.
- [ ] **S009** Compute simultaneous visibility, enforce both elevation limits and minimum shared duration, flag impossible pairings and show shared windows on map, timeline and panel. Progress: windows in which both stations are above their limits for a set time show in the list, on the timeline, in the elevation chart and in the panel, and partners are on the map. A partner too far away for an orbit is marked. Checked against both stations' look angles second by second. Open: the windows on the map.
- [ ] **S010** Auto-select next pass, prioritize mutual passes or select only mutual passes. Respect minimum elevation, manual selection through loss of signal, sticky mode and last transmitter preference. Progress: the next pass, shared passes first, or only shared passes are selected without a click. A chosen pass stays until it sets, and then the same satellite if wanted. The downlink is kept for each satellite. Open: transmitters from a catalog.

## Supervised following and logging

- [ ] **S011** Inspect active transmitters, uplink and downlink ranges, mode, tones and computed shifts. Choose automatically by supported bands or assign each VFO manually.
- [ ] **S012** Correct both Doppler directions, link VFOs for linear or inverted transponders, retain manual offsets, recenter and disengage on an intentional band change.
- [ ] **S013** Configure split and uplink tone on the intended VFO only. Support duplex satellite mode where available, restore prior state and avoid unsafe swaps while keyed.
- [ ] **S014** Account for tuning latency with a half-second prediction, 1 kHz FM correction steps on the IC-9700, USB for FT modes and a 600 Hz CW beacon listening offset.
- [ ] **S015** Coordinate permitted rotor following, receiver mode, decoder selection and receive-only pass recording at acquisition and loss. Distinguish packet BPSK from telemetry and keep uplink audio out.
- [ ] **S016** Propose satellite propagation and name in a contact during an active pass. Preserve existing values and enable satellite filtering and review in Logger. Progress: `watch --publish` tells the station which satellites are up. FathomLogger offers those names for a contact without replacing one, records satellite, uplink and downlink, and finds contacts by satellite. Open: frequencies of the pass, and a contact logged during a real one.

## Tracking details

- [ ] **S017** Animate labeled spacecraft, shadow and selected state, corrected transmitter hover cards, past and future path styles, ten-minute annotations and partner markers. Progress: the sky chart marks the stretch that may be seen by eye, and partners are on the map. The Earth's shadow at the satellite's height can be drawn there, and a shaded satellite is labeled. Open: hover cards, path styles and time marks.
- [ ] **S018** Watch local element files, support manual and authenticated URL refresh, show counts and errors, prioritize operator overrides and use the secondary catalog last. Progress: watched files are read again when they change. Lists are refreshed by hand, also from an address with a login, and show counts and errors. The operator's own elements can come first and the secondary catalog comes last. Open: a real site that needs a login.
- [ ] **S019** Provide a test announcement through the event log, speech and authorized push channels. Apply mute and offline policy to upcoming, rise and mutual-pass alerts. Progress: a test announces the selected pass as set up, and the page lists what it has said. Shared windows are announced too. Everything works offline. Open: push services.
- [ ] **S020** Support supervised one-time uplink synchronization for single-address CAT radios. Set tone and split while unkeyed, return to receive, clear split on release and honor voice versus data selection.

## Pass workspace

- [ ] **S021** Feature, hide, order, reset and recolor telemetry rows. Distinguish daylight at home, satellite eclipse and optical visibility with configurable twilight. Progress: the app view tells daylight, each twilight and night at the station, sunlight, partial shade and eclipse at the satellite, and when a pass may be seen by eye for a chosen twilight. The sun and the eclipses agree with Skyfield and DE421. The readings of the satellite can be hidden, ordered, made to stand out and reset. Open: a pass watched by eye.
- [ ] **S022** Separate receivable and workable candidates using known rig ranges. Include satellites rising in the next hour or above the horizon for five more minutes, count down and allow bulk tracking. Warn when range information is incomplete.

## Acceptance exercise

Load conflicting orbital sources and two partner grids. Compare common visibility against fixed times. Select a pass manually during automatic tracking, change band and disconnect the simulated rotor. Check the override wins, recording closes, no automatic rearm occurs and Logger receives one reviewed draft.
