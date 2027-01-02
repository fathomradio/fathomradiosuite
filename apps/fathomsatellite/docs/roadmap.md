# FathomSatellite roadmap

[Suite planning](https://github.com/fathomradio/fathomradiosuite/issues/1) · FathomMap · [Architecture](architecture.md)

## Where things stand

On 2027-01-01.

- **To build:** nothing here. The [goals for the suite](https://github.com/fathomradio/fathomradiosuite/issues/2) that touch this app are built: shared recordings, units and theme.
- **Needs a radio, a rotator and real passes:** [#10](https://github.com/fathomradio/fathomradiosuite/issues/10).

## 1. Offline foundation

The workspace provides a pass selector and an offline CLI. Check visibility boundaries, Doppler sign and invalid measurements. Keep these checks independent of hardware and network access.

## 2. Predict passes from offline orbital elements

Import timestamped TLE and OMM data with an explicit source and freshness policy. Propagate with an independently licensed SGP4 implementation. Compare position, velocity, AOS, maximum elevation and LOS against published vectors, including no-pass, ongoing and grazing cases. Flag stale elements and poor clocks. Keep updates opt-in.

## 3. Display ground tracks, footprints and pass alerts on FathomMap

Consume FathomMap. Plot observer, path, footprint and visibility windows from recorded passes. Verify polar and date-line crossings, accessible next-pass lists and deduplicated AOS and LOS alerts offline. Allow ISS and amateur satellite favorites. Done: map items from `passes --publish`, the `next` and `watch` commands, and the [app view](../README.md#app-view).

## 4. Coordinate duplex tuning, rotators and satellite logging

Preview Doppler and transponder inversion against recorded passes. Exercise receive tracking first. Route authorized changes through station leases, limits and local overrides. Test loss of time, owner, orbit and telemetry. Never resume on reconnect. The station owns the rotator and tuning: this app asks for a short tracking lease that the operator approves, and it ends on any lost link. Hand one reviewed contact with satellite, band pair and UTC to Logger.

Done with a simulated radio and rotator: the app page [tracks a pass](../README.md#track-a-pass) under the station's lease and hands a reviewed contact to Logger. It can also set the uplink by split. It can record what is received. What is left is in [#10](https://github.com/fathomradio/fathomradiosuite/issues/10).

## Feature-gap audit

Both are built as previews in the CLI (`route`, and `doppler --strategy` with its offsets).

- Rotator path planning: plan, as a preview, the rotator route for passes that cross a cable wrap, dead spot or azimuth limit. The station owner decides whether any motion happens.
- Doppler calibration and tuning strategy: add frequency calibration offsets to the Doppler preview, which S012 already plans to retain as manual offsets, and let the preview choose which side of the link stays fixed at the satellite. The choice of strategy is the new part. Display only.

### Planned coverage

The state of each group of acceptance rows in [operating-coverage.md](operating-coverage.md).

- S001 to S003 and S018: satellite catalog, transmitter data, and opt-in element refresh and sources. Left: a request to CelesTrak and a site with a login.
- S004 to S006: live readout and countdown, sky, timeline and Earth views, and calendar export. Done.
- S007 and S019: pass announcements. Done.
- S008 to S010 and S022: sked partners, mutual windows, pass selection and cycling. Done.
- S011 to S015 and S020: transmitter inspection, duplex tuning, tones, latency and pass recording. Transmitters can be inspected, and a pass can be followed both ways. It can be recorded, and FathomDigital can change to the mode that reads it and back. Left: tests with real equipment.
- S016: satellite fields for Logger. Done.
- S017 and S021: eclipse and optical visibility. Done.

### Low priority

All three are done: the page can plan at another time that stands still or runs, catalog numbers above 99,999 are read in their Alpha-5 form, and the page shows where the sun and the moon stand to check an antenna against.

## Release evidence

Track the [satellite operation acceptance checklist](operating-coverage.md) alongside these milestones. It expands the existing work into 22 independently reviewable requirements. The [suite index](https://github.com/fathomradio/fathomradiosuite/issues/1) says where the open work of every app is.

Record the commit, OS, toolchain, fixture provenance, supported device versions and known limitations for each release. Distinguish simulated results from equipment tests. Before packaging, exercise offline startup, missing devices, loss of station services and recovery without automatic control actions. Use the shared installer and signed update policy when available.
