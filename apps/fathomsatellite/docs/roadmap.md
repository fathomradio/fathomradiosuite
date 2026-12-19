# FathomSatellite roadmap

[Suite planning](https://github.com/fathomradio/fathom/issues/26) · [FathomMap](https://github.com/fathomradio/fathom/issues/27) · [Architecture](architecture.md)

## 1. Offline foundation

[Workspace and contracts](https://github.com/fathomradio/fathomsatellite/issues/1) provide a pass selector and an offline CLI. Check visibility boundaries, Doppler sign and invalid measurements. Keep these checks independent of hardware and network access.

## 2. Predict passes from offline orbital elements

[Implementation issue #2](https://github.com/fathomradio/fathomsatellite/issues/2)

Import timestamped TLE and OMM data with an explicit source and freshness policy. Propagate with an independently licensed SGP4 implementation. Compare position, velocity, AOS, maximum elevation and LOS against published vectors, including no-pass, ongoing and grazing cases. Flag stale elements and poor clocks. Keep updates opt-in.

## 3. Display ground tracks, footprints and pass alerts on FathomMap

[Implementation issue #3](https://github.com/fathomradio/fathomsatellite/issues/3)

Consume [FathomMap](https://github.com/fathomradio/fathom/issues/27). Plot observer, path, footprint and visibility windows from recorded passes. Verify polar and date-line crossings, accessible next-pass lists and deduplicated AOS and LOS alerts offline. Allow ISS and amateur satellite favorites.

## 4. Coordinate duplex tuning, rotators and satellite logging

[Implementation issue #4](https://github.com/fathomradio/fathomsatellite/issues/4)

Preview Doppler and transponder inversion against recorded passes. Exercise receive tracking first. Route authorized changes through station leases, limits and local overrides. Test loss of time, owner, orbit and telemetry. Never resume on reconnect. Hand one reviewed contact with satellite, band pair and UTC to Logger.

## Release evidence

Track the [satellite operation acceptance checklist](operating-coverage.md) alongside these milestones. It expands the existing work into 22 independently reviewable requirements. [Suite tracking](https://github.com/fathomradio/fathom/issues/46) records cross-app results.

Record the foundation revision, OS, toolchain, fixture provenance, supported device versions and known limitations for each release. Distinguish simulated results from equipment tests. Before packaging, exercise offline startup, missing devices, loss of station services and recovery without automatic control actions. Use the shared installer and signed update policy when available.
