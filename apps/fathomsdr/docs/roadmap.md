# FathomSDR roadmap

[Suite planning](https://github.com/fathomradio/fathom/issues/26) · [FathomMap](https://github.com/fathomradio/fathom/issues/27) · [Architecture](architecture.md)

## Where things stand

On 2027-01-01.

- **Built, not yet tried on real receivers:** an RTL-SDR through `rtl_tcp`, Airspy, HackRF, SDRplay and others through SoapySDR ([#2](https://github.com/fathomradio/fathomsdr/issues/2)), a KiwiSDR over the network ([#77](https://github.com/fathomradio/fathomsdr/issues/77)), and moving them for a search or a scan ([#65](https://github.com/fathomradio/fathomsdr/issues/65)). Also changing one while it runs, following a signal past the edge of the capture, converters, and the antenna voltage through SoapySDR ([#70](https://github.com/fathomradio/fathomsdr/issues/70)). All since 2026-12-30, the KiwiSDR on 2027-01-01.
- **To build:** live receivers in the app view, with the width of a live device and its search for stations (parts of R005, R006 and R009, [coverage](operating-coverage.md)). For the goals of the suite, `fathomsdr hunt` listens for the logger's stations in the background ([scanning with further receivers](https://github.com/fathomradio/fathom/issues/229)). It only receives. The [index of the goals](https://github.com/fathomradio/fathom/issues/227) has all ten areas.
- **Built on 2026-12-31:** AM stereo (C-QUAM), from the rules of the United States. No station off the air was heard with it yet.
- **Decided against:** tagged artist and title in RDS (RadioText+).
- **Needs receivers and stations:** [#31](https://github.com/fathomradio/fathomsdr/issues/31).

## 1. Offline foundation

[Workspace and contracts](https://github.com/fathomradio/fathomsdr/issues/1) provide a pure receiver planner and an offline CLI. Check exact edge fits, guards, signed offsets and rejection of a whole plan when one channel is invalid. Keep these checks independent of hardware and network access.

## 2. Read timestamped I/Q recordings and receive-only hardware streams

[Implementation issue #2](https://github.com/fathomradio/fathomsdr/issues/2)

Start with a documented recording format and RTL-SDR. Specify sample rate, center frequency, UTC, I/Q order, gain and discontinuities. Verify clipping, retunes, backpressure and removal with fixtures before enabling Airspy, SDRplay or HackRF adapters. Do not expose transmit functions.

[Receiver audio and scheduled I/Q recordings (#20)](https://github.com/fathomradio/fathomsdr/issues/20) work from recordings and other running sources. They take a live receiver too since [#63](https://github.com/fathomradio/fathomsdr/pull/63), [#64](https://github.com/fathomradio/fathomsdr/pull/64) and [#66](https://github.com/fathomradio/fathomsdr/pull/66). No real one has been tried.

## 3. Build a multi-receiver workspace with replay and scanning

[Implementation issue #3](https://github.com/fathomradio/fathomsdr/issues/3)

Channelize independent passbands and demodulate AM, FM, SSB and CW audio using shared DSP. Add memories, scan dwell and measured signal detection. Reuse the waterfall and bounded replay. Verify tuning, dropped samples and CPU use with two carriers on desktop and Pi 5.

[FM and AM broadcasts (#34)](https://github.com/fathomradio/fathomsdr/issues/34) work on recordings: stereo, a search for stations, and their names and texts (RDS). On the command line they also work with a live receiver.

Receivers, memories, scanning, replay and the [app view](../README.md#app-view) work on recordings. On the command line, receivers and scanning also take a live receiver, and a scan moves it between memories. The Pi 5 measurement is open.

## 4. Route receiver streams to CW and Digital and publish map observations

[Implementation issue #4](https://github.com/fathomradio/fathomsdr/issues/4)

Negotiate versioned receive streams with the foundation. Verify sample continuity, retune epochs, per-client backpressure and recovery. Pass only known positions to [FathomMap](https://github.com/fathomradio/fathom/issues/27). Demonstrate two clients, a stalled subscriber and zero transmit commands.

`fathomsdr serve` carries a recording's I/Q and one receiver's audio over Fathom's receive stream contract, and `scan --publish` sends observations with known positions. Tests cover two clients, a stalled one, a retune and a reconnect. [Other decoders](https://github.com/fathomradio/fathomsdr/issues/21) read raw audio or filtered I/Q from `fathomsdr pipe`, on standard output or UDP. The apps read the stream in their own repositories: [CW network I/Q](https://github.com/fathomradio/fathomcw/issues/168).

## Release evidence

Track the [receive workspace acceptance checklist](operating-coverage.md) alongside these milestones. It expands the existing work into 13 independently reviewable requirements. The [suite index](https://github.com/fathomradio/fathom/issues/26) says where the open work of every app is.

Record the foundation revision, OS, toolchain, fixture provenance, supported device versions and known limitations for each release. Distinguish simulated results from equipment tests. Before packaging, exercise offline startup, missing devices, loss of station services and recovery without automatic control actions. Use the shared installer and signed update policy when available.
