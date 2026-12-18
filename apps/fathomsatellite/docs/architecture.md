# FathomSatellite architecture

FathomSatellite owns orbital predictions and pass operation. A portable operator can plan from saved data without connecting to a station. The first milestone accepts a supplied visibility interval and radial speed. It makes no prediction about an actual spacecraft.

## Implemented boundary

```text
preview arguments -> fathomsatellite-cli -> fathomsatellite-core -> text
                                            Pass and Phase
                                            next_pass
                                            downlink_hz
```

The CLI parses signed Unix seconds in UTC, unsigned carrier Hz and signed radial speed in whole metres per second. The library has no I/O or system clock. Pass intervals include acquisition and exclude loss of signal. The selector skips ended passes and returns the earliest acquisition still relevant, with earlier loss breaking ties. An empty schedule returns no pass. Visibility describes the supplied interval only.

Positive range rate means increasing distance. The preview computes the first-order received carrier as nominal Hz times (1 − range rate / 299792458), rounded to the nearest Hz. Integer intermediates prevent rounding at intermediate steps. The 12 km/s bound limits the preview to Earth satellite examples. The calculation excludes transponder translation, station calibration and relativistic effects. It must never be used as an uplink command.

## Planned data flow

| Component | Input and output | Failure behavior |
| --- | --- | --- |
| Element store | Import TLE or OMM locally. Index by catalog ID, epoch, provenance and content digest. Retain the last valid set. | Reject corrupt or inconsistent records. Mark stale epochs. Refresh only on request. |
| Propagator | Convert elements and UTC into position and velocity with a reviewed SGP4 implementation. Declare reference frame, units and time scale at every boundary. | Report unsupported elements and propagation errors. Never substitute a previous position silently. |
| Observer and pass planner | Use WGS84 latitude, longitude and height, horizon mask and observer velocity to derive azimuth, elevation, range and range rate. Refine threshold crossings and peak elevation. | Represent no pass, already visible and still visible at the end of the search separately. Recompute on observer or clock changes. |
| Views and alerts | Send timestamped ground tracks and footprints to FathomMap. Offer a keyboard-accessible UTC list, local-time display and alerts keyed by observer, catalog ID and pass. | Keep the list usable without map data. Invalidate obsolete alerts after element changes. Keep exact observer coordinates private. |
| Station adapter | Send reviewed tuning and rotor requests to the local station owner. Include pass ID, timestamp, expiration and equipment profile. | Require compatible versions, current telemetry and positive authorization. Drop pending actions on disconnect. |
| Logger adapter | Offer a reviewed satellite QSO with stable ID, UTC, satellite, mode, frequency pair, station and grids. | Retain a pending handoff until acknowledged. Retry a contact idempotently. Never replay a radio request. |

## Equipment control

Start with a recorded pass and a simulated rotator. Progress from preview to explicitly armed receive tracking. A later duplex profile must describe uplink and downlink bands, inversion, transponder offsets, tuning step and receiver isolation. FathomSDR can supply a receive stream. FathomCW and FathomDigital retain their decoders. Reuse the shared station API, theme, UI and map at tested foundation revisions.

The station owner checks antenna sharing, slew limits, cable wrap, end stops and lease expiration. A pass alert, approaching acquisition or clicking a map marker cannot authorize motion or transmission. Clock jumps, stale elements, owner loss, local stop and pass end invalidate armed actions. Stop motion safely, release the lease and require fresh approval. Test all transitions against a fake station before connecting equipment.

## Verification strategy

Keep deterministic fixtures for invalid intervals, exact acquisition and loss, overlapping passes, Doppler sign and overflow. Add independently sourced orbital reference vectors, high-latitude observers, date-line crossings, grazing passes, continuous visibility, stale clocks and recorded equipment replies as the corresponding modules land. Report simulated and on-air results separately.
