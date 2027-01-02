# Fathom suite roadmap

**A contact must survive a network outage, a coordinator crash or the loss of another application.** Save locally first. Show when only one copy exists. Require evidence from stored records before declaring a log synchronized.

Work is sorted by area, and areas can move at the same time. Close an issue only when it contains tested versions, reproducible results and what is still limited. A change to this page does not complete anything.

## Where things stand

On 2027-01-01.

| Area | State |
| --- | --- |
| Shared foundation, station panel and pairing | Finished |
| Logging on several computers | Built. A test with two laptops is left: [#7](https://github.com/fathomradio/fathom/issues/7) |
| Map | Built, with the US weather radar. Real traffic is left: [#7](https://github.com/fathomradio/fathom/issues/7). Some layers wait for public domain data: [#26](https://github.com/fathomradio/fathom/issues/26) |
| Station, workspace and radio control | Built, with 52 native receive profiles, three kinds of rotator controllers and the band scope of seven Icom radios. Waits for checks: [#7](https://github.com/fathomradio/fathom/issues/7) |
| Field use and recovery | Built. A trial activation is left: [#7](https://github.com/fathomradio/fathom/issues/7). Band conditions wait for a public domain source: [#26](https://github.com/fathomradio/fathom/issues/26) |
| Voice, contests, several transmitters | Built, waits for a check with real radios: [#7](https://github.com/fathomradio/fathom/issues/7) |
| Remote access and releases | Remote operation is built, waits for checks with phones: [#7](https://github.com/fathomradio/fathom/issues/7). Linux has Debian, RPM and Arch packages of the station. Installing updates from the desktop apps is built and waits for the maintainer's key ([updates.md](updates.md)). Windows and macOS packages wait for computers to try them on, and stay unsigned: [#15](https://github.com/fathomradio/fathom/issues/15) |
| Live SDR receivers | Built in FathomSDR for RTL-SDR, Airspy, HackRF, SDRplay, KiwiSDR over the network and others, on the command line and in its window, and as an input of FathomCW. None has been tried yet: [FathomSDR #31](https://github.com/fathomradio/fathomsdr/issues/31) |
| Goals for the suite | 106 built, 1 partly there, 2 decided against: [#227](https://github.com/fathomradio/fathom/issues/227) |
| Checks with equipment | [#7](https://github.com/fathomradio/fathom/issues/7) |

The seven checklists have 246 rows:

| Checklist | Done | Built, waits for a check | To build | Waits for something | Decided against |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Map](map-coverage.md) | 12 | 14 | 0 | 3 | 1 |
| [Station](station-coverage.md) | 4 | 38 | 0 | 4 | 5 |
| [Logger](https://github.com/fathomradio/fathomlogger/blob/main/docs/operating-coverage.md) | 21 | 46 | 0 | 1 | 1 |
| [Digital](https://github.com/fathomradio/fathomdigital/blob/main/docs/operating-coverage.md) | 2 | 52 | 0 | 0 | 2 |
| [CW](https://github.com/fathomradio/fathomcw/blob/main/docs/operating-coverage.md) | 1 | 4 | 0 | 0 | 0 |
| [SDR](https://github.com/fathomradio/fathomsdr/blob/main/docs/operating-coverage.md) | 0 | 13 | 0 | 0 | 0 |
| [Satellite](https://github.com/fathomradio/fathomsatellite/blob/main/docs/operating-coverage.md) | 15 | 7 | 0 | 0 | 0 |
| **All** | **55** | **174** | **0** | **8** | **9** |

Each checklist starts with the rows of each state and what they need. What can still be built is in [#26](https://github.com/fathomradio/fathom/issues/26).

Since 2026-12-30 the suite is under GPL-2.0-or-later, and [outside code](../CONTRIBUTING.md#outside-code) with a fitting license may be used with credit. A search for such sources on 2026-12-30 unlocked the HADES satellites, AM stereo, JS8 and more slow-scan picture formats. Icom's network connection (F024) was built on 2027-01-01 from an [MIT source](https://github.com/nonoo/kappanhang). KiwiSDR network receivers (part of R001), chosen on 2027-01-01 as the next large feature, were built the same day from a [GPL-2.0-or-later source](https://github.com/jks-prv/kiwiclient).

## What comes first

Decided by the maintainer on 2026-12-25:

1. **Receive.** Finish the receive checks with real radios and real signals: the parts "Receive only" of the checks in each repository, listed in [#26](https://github.com/fathomradio/fathom/issues/26).
2. **Contests, with sending.** After that the suite puts contest operation first and becomes a suite that transmits. Contest sessions, message keys, voice keying, several radios and interlocks are built and wait for a dummy load: see [Voice, contests and several transmitters](#voice-contests-and-several-transmitters). ARRL Field Day, Winter Field Day, the North American QSO Party and CQ World Wide come first. What a serious entry still lacks is listed in [FathomLogger #214](https://github.com/fathomradio/fathomlogger/issues/214).

Built for these four contests and CQ WPX, and waiting for a dummy load:

- Their scoring, checks and Cabrillo files, in FathomLogger.
- Contest mode: Enter goes through a contact one step at a time, and a CQ that the operator started can repeat. The limits are in the [station API](station-api.md#a-repeated-cq).
- A radio's CW jack keyed by a line of a serial port, in FathomCW.
- A contact from FathomDigital brings its contest exchange to the logger.
- One switch for an unassisted entry, which hides spots and copied CW in FathomLogger and FathomCW.
- Spots that show what a station brings to the contest, in FathomLogger.
- RTTY, PSK and typed text from the function keys of FathomLogger, and phone messages that say calls and serial numbers from the operator's own recordings.
- FT8 and FT4 contacts that one press carries through with a chosen station, and a CQ that repeats while the operator sits there, in FathomDigital.
- One continuous recording of a contest, in FathomLogger.
- A change of CW speed, and a corrected call, in the middle of a message, in FathomCW.
- Two radios with an entry line and an ear each, and practice against made-up stations, in FathomLogger.

The safety rules do not change with this. An operator starts each transmission, the station has one owner of the transmitter, and the watchdog and the stop control stay. The first sending is into a dummy load.

## Goals for the suite

The maintainer asked on 2026-12-25 that the suite can do everything in ten areas. [#227](https://github.com/fathomradio/fathom/issues/227) is their index, and each area has an issue with its single goals. They are apart from the 246 rows above. Built means that it works in tests on Linux, not that it was tried with a radio.

| Area | Tracked in | Built | Partly | Missing | Decided against |
| --- | --- | ---: | ---: | ---: | ---: |
| Intelligent station hunting | [FathomLogger #220](https://github.com/fathomradio/fathomlogger/issues/220) | 10 | 0 | 0 | 0 |
| Advanced spotting network | [FathomLogger #221](https://github.com/fathomradio/fathomlogger/issues/221) | 9 | 0 | 0 | 1 |
| Intelligent automatic scanning | [Fathom #229](https://github.com/fathomradio/fathom/issues/229) | 10 | 0 | 0 | 0 |
| Advanced waterfall and spectrum | [Fathom #230](https://github.com/fathomradio/fathom/issues/230) | 10 | 0 | 0 | 0 |
| POTA and field operations | [FathomLogger #222](https://github.com/fathomradio/fathomlogger/issues/222) | 11 | 0 | 0 | 1 |
| FathomRemote | [Fathom #231](https://github.com/fathomradio/fathom/issues/231) | 15 | 0 | 0 | 0 |
| Propagation intelligence | [FathomLogger #223](https://github.com/fathomradio/fathomlogger/issues/223) | 10 | 0 | 0 | 0 |
| Advanced CW intelligence | [FathomCW #233](https://github.com/fathomradio/fathomcw/issues/233) | 10 | 0 | 0 | 0 |
| Radio and station automation | [Fathom #232](https://github.com/fathomradio/fathom/issues/232) | 11 | 0 | 0 | 0 |
| Unified experience | [Fathom #233](https://github.com/fathomradio/fathom/issues/233) | 10 | 1 | 0 | 0 |
| **All 109** | | **106** | **1** | **0** | **2** |

Contests come first. Of the goals, one is open:

- **Updates that install themselves:** built, and waits for the maintainer's key and a first published version. See [updates.md](updates.md).

Decided on 2027-01-01: what needs someone's permission asked for first is left out. That drops the last part of two goals. What is built of them stays:

- **Spots straight from the SOTA site:** its terms need an agreement. The POTA and WWFF sites are read.
- **Spotting at the Parks on the Air site:** it would need the site's permission. Spots go out through a cluster.

## Ownership

Fathom owns shared infrastructure. Station management extends fathom-stationd. Each app retains a standalone path. The original four apps use the shared foundation. FathomSDR and FathomSatellite join through separate compatibility checks.

- [FathomCW](https://github.com/fathomradio/fathomcw/blob/main/docs/ROADMAP.md) — CW decoding, skimming and keying.
- [FathomDigital](https://github.com/fathomradio/fathomdigital/blob/main/docs/roadmap.md) — Digital modes, messaging and exchange completion.
- [FathomModem](https://github.com/fathomradio/fathommodem/blob/main/docs/roadmap.md) — HF transport and host protocols.
- [FathomLogger](https://github.com/fathomradio/fathomlogger/blob/main/docs/roadmap.md) — Authoritative logs, clubs, awards and contest workflows.
- [FathomSDR](https://github.com/fathomradio/fathomsdr/blob/main/docs/roadmap.md) — Receive hardware, channelization and the receiver workspace.
- [FathomSatellite](https://github.com/fathomradio/fathomsatellite/blob/main/docs/roadmap.md) — Pass prediction, ground tracks and supervised tracking.

## Shared features and delivery order

[Suite tracker #26](https://github.com/fathomradio/fathom/issues/26) coordinates these plans. Keep the acceptance checks below. Each app can upgrade to a tested foundation revision independently.

| Where the operator works | Responsibility | First useful result |
| --- | --- | --- |
| [FathomMap](https://github.com/fathomradio/fathom/issues/27) in Fathom | Shared geography, rendering, layer controls and accessible results | Locate a station by grid without internet access |
| [FathomLogger](https://github.com/fathomradio/fathomlogger/blob/main/docs/roadmap.md) | Offline log, band map, history, recommendations and FathomVoice | Review a spot and save a contact locally |
| [FathomCW](https://github.com/fathomradio/fathomcw/blob/main/docs/ROADMAP.md) | CW signal tracking, practice, replay and keying | Recover a missed callsign while reception continues |
| [FathomDigital](https://github.com/fathomradio/fathomdigital/issues/16) | Digital exchanges, FathomPacket, messaging and file transfer controls | Show a decoded position and the age of its report |
| [FathomModem](https://github.com/fathomradio/fathommodem/blob/main/docs/roadmap.md) | Transport, progress, resume and link measurements | Recover a transfer after a disconnect |
| [FathomSDR](https://github.com/fathomradio/fathomsdr/blob/main/docs/roadmap.md) | RF capture, channel planning and independent receivers | Validate a pair of channels against one sampled passband |
| [FathomSatellite](https://github.com/fathomradio/fathomsatellite/blob/main/docs/roadmap.md) | Pass prediction, rise and set alerts, Doppler calculations, full duplex and rotator tracking | Preview a supplied pass and downlink correction offline |

### FathomMap

Use the [map and propagation checklist](map-coverage.md) for detailed layer behavior and acceptance.

Build one reusable `@fathom/map` package alongside the shared UI and waterfall. Start with a local grid and a synchronized keyboard-accessible station list. Ship an offline base layer only with redistribution rights and attribution. Support operator-supplied regional packs. Opening a map must never initiate a download, transmit coordinates or require an account.

- **Inputs.** Accept a stable source ID, UTC observation time, layer, label, position or Maidenhead locator, precision and optional frequency. Draw a grid as an area. Keep unknown locations in the list. A callsign prefix alone cannot locate a station.
- **Geometry.** Calculate distance, initial bearing, short and long great-circle paths and the UTC greyline locally. Break tracks at the date line. Handle polar day, coincident points and undefined bearings explicitly. Sunrise, sunset and civil, nautical and astronomical twilight times for a position, and upcoming greyline windows between two positions, are computed offline in `@fathom/map/sun` and shown by `SunCard` ([#65](https://github.com/fathomradio/fathom/issues/65)).
- **Layers.** Logger supplies worked and confirmed entities, grids, DX spots, parks and summits. CW supplies confirmed spots. Digital supplies packet positions and digital reports. Modem supplies peer events when a position is available. SDR supplies geolocated observations when available. Satellite supplies ground tracks, footprints and pass times. Label predictions separately from observations, show source and freshness, and allow each layer to be disabled.
- **Actions.** Selection highlights the same item in the map, band map and list. Tuning requires a separate action and current station state. Opening a log draft does not save it. The package never drives CAT, PTT or rotators. A headless process publishes events and needs no renderer. Include accessible layer controls, an offline location search and explicit attribution in exported views.

**First integration test.** With networking off, show a confirmed CW spot with a known grid in CW and Logger. Verify matching range and bearing. Select the spot, tune explicitly, review and save one contact. Replay the event after reconnect. The log still has one record and the worked layer updates. Repeat with an unknown grid and with CAT disconnected. Manual logging still works, and no stale frequency is inserted.

### Operating coverage

The [suite tracker](https://github.com/fathomradio/fathom/issues/26) follows these acceptance checklists through delivery. A checked requirement needs evidence from its owner. For features spanning apps, verify both sides of the handoff. The scope includes equipment, provider and deployment variants. Record an unavailable interface as an outstanding gap.

| Owner | Scope | Requirements |
| --- | --- | ---: |
| [FathomMap](map-coverage.md) | Map and propagation | 30 |
| [Fathom](station-coverage.md) | Shared station and workspace | 51 |
| [FathomLogger](https://github.com/fathomradio/fathomlogger/blob/main/docs/operating-coverage.md) | Logging and hunting | 69 |
| [FathomDigital](https://github.com/fathomradio/fathomdigital/blob/main/docs/operating-coverage.md) | Digital operating | 56 |
| [FathomCW](https://github.com/fathomradio/fathomcw/blob/main/docs/operating-coverage.md) | CW reception | 5 |
| [FathomSDR](https://github.com/fathomradio/fathomsdr/blob/main/docs/operating-coverage.md) | Receive workspace | 13 |
| [FathomSatellite](https://github.com/fathomradio/fathomsatellite/blob/main/docs/operating-coverage.md) | Satellite operation | 22 |

**Delivery order.** Start with the offline map, identity and log. Integrate live observations, award rules and supervised station actions next. Validate external services, device-specific behavior and secondary displays independently. Keep network access off until configured. Scheduled image playback stays in simulation under the current transmit policy.

**Cross-app exercise.** Send the same observation from a decoder and a spot feed. Inspect its location and worked status, open a draft, approve one contact and replay both inputs. Verify exactly one contact, one change of credit and no duplicate outbound delivery. Repeat offline, with a missing locator, after expiration of a station lease and across a UTC day change.

### Shared station services

[Station and workspace requirements](station-coverage.md) cover radio, audio, location, displays and lifecycle management.

[FathomRig](fathomrig.md#parity-and-rollout) tracks native CAT coverage, controller interoperability and the per-model checks required before changing defaults. Remaining native meters, memories, split and XIT, network radios, IF routing and PTT methods are rows of the [station checklist](station-coverage.md), and [#26](https://github.com/fathomradio/fathom/issues/26) lists what they wait for. `fathom-rig` now has one passive read and tune API for every transport (`Link::read`, `Link::tune`) and `CatWatch`, a background poller with reconnect backoff, a change feed and `QsyRadio`. Link strings (`fathom_rig::link`, `fathom-stationd --cat`) and Kenwood CAT on a serial port (feature `serial`) are in as well. `RigctldManager` supervises an opt-in loopback `rigctld`: it restarts it with backoff, explains failures from its log, and uses one that already runs without stopping it. That completed [#41](https://github.com/fathomradio/fathom/issues/41). FathomCW uses the shared radio list, `rigctld` helpers and tuning, and supervises `rigctld` itself.

1. **Station setup and recovery.** Add first-run setup and an app launcher to the station panel. Share home, portable and club profiles for radio, CAT, audio routing, antenna, amplifier and rotator. Expose input meters, clipping, clock accuracy, device changes, owner, transmit status, reconnect state and local emergency stop. Profile changes must disarm pending transmissions. `fathom-audio` labels sound-server devices, refuses a rate a sound server would resample, waits for a busy device and has separate first-audio and between-callback stall limits. The `alsa-direct` feature reads a card through `plughw` without resampling ([#40](https://github.com/fathomradio/fathom/issues/40)).
2. **SDR and replay.** FathomSDR owns receiver drivers, channelization, demodulation, memories, scanning, detection, signal classification and its multi-receiver UI. Recorded input, RTL-SDR, Airspy, SDRplay and receive-only HackRF are built and wait for a check with real receivers. Monitor AM, FM, SSB and CW audio. Fathom owns reusable DSP, bounded replay buffers, device ownership, stream metadata and routing contracts. Route selected streams to CW and Digital over the [receive stream contract](receive-streams.md) in `fathom-stream` ([#82](https://github.com/fathomradio/fathom/issues/82)). Measure dropped samples and Pi 5 load before increasing bandwidth. Replay preserves original UTC, tuning and sample rate and cannot enter a transmit path.
3. **Activity and practice.** Extend the [station API](station-api.md) with negotiated events for tuning, spots, decodes, messages, transfers, recordings and equipment state. Include an event ID, source, station, UTC, optional call and contact reference. Logger owns searchable history. Keep private payloads and audio local with explicit retention controls. Extend the suite simulator with synthetic stations, fading, interference, practice contests and file transfers. Use a separate practice log, a persistent simulation indicator and no physical output or external reporting.
4. **Field, voice and remote access.** Prove offline backup and restore before sharing logs. Exercise competing voice, CW, packet and digital requests with simulated loads. Satellite owns predictions and pass automation in FathomSatellite. Fathom owns reusable time, position, map, radio and rotator interfaces, limit enforcement and local overrides. Logger owns satellite QSO records. Existing releases must work without Satellite.
5. **Companion datagrams.** Done in [#66](https://github.com/fathomradio/fathom/issues/66). `fathom-ipc` reads and writes the messages companion programs send to a decoder: Reply, Replay, Free Text, Location, Highlight Callsign, Switch Configuration and Configure. The station relays a Reply as a spot for the operator to review and ignores the rest. No datagram keys the radio. The socket stays on `127.0.0.1`. See [decoder datagrams](station-api.md#decoder-datagrams-on-the-stations-udp-socket).

The [shared-foundation audit](https://github.com/fathomradio/fathom/issues/64) listed what was missing. What is left of it is in [checks with equipment](https://github.com/fathomradio/fathom/issues/7), [remote access and releases](https://github.com/fathomradio/fathom/issues/15) and the [suite index](https://github.com/fathomradio/fathom/issues/26).

### Release and usability checks

Use the shared UI for remappable shortcuts, keyboard navigation, screen reader labels, localized strings and offline contextual help. Test each theme without relying on color alone. Provide portable settings export without secrets, safe mode after crashes and a redacted support bundle. Exercise installer selection, compatibility checks, signed updates, rollback, log restoration and the hardware matrix below. Require no account for local use. Keep telemetry off by default and online services optional.

## Shared foundation

[Issue #10](https://github.com/fathomradio/fathom/issues/10)

Own shared crates, station daemon and UI contracts. Publish a tested revision and compatibility table. The current pin and results are in [compatibility.md](compatibility.md).

- Pin and document the reviewed foundation revision and local overrides.
- Done: all six apps use the shared crates.
- Run all apps with the daemon present and absent. Preserve standalone logging, passive receive and existing modem ports. Record supported app and daemon versions.

Follow the [CW](https://github.com/fathomradio/fathomcw/issues/114), [Digital](https://github.com/fathomradio/fathomdigital/issues/5), [Modem](https://github.com/fathomradio/fathommodem/issues/22) and [Logger](https://github.com/fathomradio/fathomlogger/pull/8) migrations. Verify [private dependency access](https://github.com/fathomradio/fathom/issues/8) without embedding credentials.

## Checks with equipment

[Issue #7](https://github.com/fathomradio/fathom/issues/7)

Maintain the simulator, hardware evidence and per-platform performance budgets.

- Build a repeatable fake station with recorded CAT replies, audio fixtures and disconnects. Test the four original apps together. Add SDR and Satellite fixtures as their station clients land.
- Publish a hardware matrix covering IC-7300 and panadapter, FT DX10, RTL-SDR V4 and Pi 5. Capture passive command traces, watchdog release, owner crash and reconnect results.
- Record CPU, memory and latency by workload and hardware. Agree regression budgets before release. Include automated cross-application regression tests in the suite test harness. Keep simulated, bench and on-air evidence separate.

Run passive tests with reporting disabled. Inspect command traces for zero PTT commands and no rigctl `t` queries. Test keying separately with fake loads. Record OS, driver, firmware, antenna path and software revisions. Include a power cut during a log commit.

## Station panel, pairing and discovery

[Issue #11](https://github.com/fathomradio/fathom/issues/11)

Own the control panel, device registry, clock health, pairing and versioned API.

- Build a station panel over fathom-stationd. Configure named rigs, audio, antenna and amplifier profiles once. Display owner, CAT, audio, clock offset, app versions, replication and backup health.
- Add opt-in discovery and authenticated pairing with expiring codes or QR, fingerprint checks and revocation. Keep existing endpoints loopback-only. Review the separate field transport before enabling it.
- Expose a versioned client API with compatibility checks and a sample read-only client. Test GPS time offline, stale telemetry, manual entry and redacted diagnostic export.

Decided on 2026-12-25:

- **Sending from another device.** A device may send all modes, CW, digital and voice, when the operator authorized it. This widens the decision of 2026-12-22 below, which allowed CW only. All three are built and tested with a simulated transmitter: texts in CW and digital modes, recorded voice messages, and a live microphone while a button is held. For every mode the device was paired by a code, its permission starts off, it is armed each time, the station keeps one owner of the transmitter and the watchdog, and a lost connection stops the transmission, which never resumes. A device that joined with the shared password never sends. Nothing sends unattended. Tracked in [#227](https://github.com/fathomradio/fathom/issues/227).

Decided on 2026-12-24:

- **Exact position.** The station panel may show the coordinates and altitude of a GPS receiver on this computer, only after the operator presses **Show**. Apps, other devices, reports and the log file never get them. Done.
- **Map data.** Zone, county, time-zone, radar, solar and propagation layers may use public domain sources only, such as the US Census Bureau and NOAA. A layer without such a source stays out. Since 2027-01-01 street maps and time-zone borders may come from OpenStreetMap data, with its credit on the map.
- **Waiting for a published document.** KiwiSDR web receivers are built in FathomSDR since 2027-01-01, from a source under GPL-2.0-or-later. The description of VBAN audio can be read since 2026-12-30, and it is built. GS-232 and SPID rotators waited as well, and are built since outside code is allowed.

Decided on 2026-12-22:

- **Panel.** The station serves the panel as a page on this computer. Any app can open it, and it works on a Pi without a screen. There is no separate panel app.
- **Pairing.** There are two ways to join. A one-time code or QR expires after 10 minutes, shows a fingerprint to check, and registers one device that can be revoked alone. A shared password is off until the operator sets one, and a device that joins with it can only view, always.
- **Permissions.** Every paired device starts as view only. The operator can grant tuning to each code-paired device separately. Sending was limited to CW from a listener's page: the operator can allow a code-paired device to send CW from a listener's page ([fathomcw#171](https://github.com/fathomradio/fathomcw/issues/171)). The decision of 2026-12-25 above widened this.
- **Rotator and tracking.** The station owns the rotator and receiver tuning. An app asks for a short tracking lease that the operator approves. A pointing request from a map or roster turns the antenna only when the operator presses **Turn** on the station panel, once, by the shortest way within the limits (API 1.19). The lease ends on any lost link, stale reading or local stop, and never resumes by itself. Built for receiving as the [tracking lease](station-api.md#tracking-lease), answered on the panel. It has been used with a stand-in radio, simulated rotator controllers and Hamlib's dummy rotator only. Transmit frequencies and tones are not part of it.

Done: `fathom-stationd --panel` serves a [page](station-api.md#station-panel) on this computer with the radio, transmit state, audio, clock and connected apps, saves the redacted report, and stops transmitting at a press. `--gateway` lets devices the operator accepted see the dial from a private address, and tune when allowed, with one-time codes, a view-only shared password and removal one by one. Options can be [saved as a named setup](station-api.md#saved-setups) for a radio, sound card, antenna and amplifier, and an app can report contacts that wait and its last backup. `--gateway-announce` lets [other computers find the gateway](gateway-design.md#finding-the-station). `--gateway-receive` lets devices the operator chose [hear a receiver and see its waterfall](gateway-design.md#receive-audio-and-waterfall). Still open: a [check with real phones](gateway-design.md#checklist-with-real-devices). The [pairing and gateway design](gateway-design.md) was reviewed on 2026-12-22.

In one panel, select a rig and see audio routing, active clients, pending QSOs and last backup. Unplug CAT and verify that stale values stop filling entries. A support bundle must omit tokens, private logs and precise locations by default.

## Logging on several computers

[Issue #12](https://github.com/fathomradio/fathom/issues/12)

Provide authenticated transport and stable device identities. Leave log persistence with Logger.

- Implement personal and club roles, shifts, assistants, per-position radio pairing and source attribution. Preserve lossless ADIF and operator history.
- Commit the QSO and outgoing event locally together. Deliver removable-media exchange before authenticated live replication. Verify stored IDs and revisions, replay gaps and surface conflicts.
- Pass all Logger roadmap interruption tests, including restoring an old server with an empty outgoing queue. Two laptops must converge after duplicate replay and interrupted edits.

Decided on 2026-12-22: the operator chooses how a log is shared. With a coordinator, one laptop passes copies to the rest. Without one, every laptop exchanges copies with every other. Both use the same stored IDs, revisions and conflict review, both show which devices are behind, and neither is needed to save a contact. Build the coordinator first.

Decided on 2026-12-24: a shared club log has no roles. Everyone who joined can correct any contact, all versions are kept, and every change can be traced and taken back. The club roles in the list above are not built unless this is asked again.

Done: the [coordinator](https://github.com/fathomradio/fathomlogger/blob/main/docs/field-sync.md#share-over-a-private-network), with one-time codes, a check of the fingerprint, a list of computers and how far behind each is. Also done: [every laptop with every other](https://github.com/fathomradio/fathomlogger/blob/main/docs/field-sync.md#every-computer-with-every-other), where one operator's yes or no counts for all. The tests of both pass on one computer. Every operator who joined may correct any contact, and all versions are kept. Still open: the test with two laptops.

Run the [Logger field tests](https://github.com/fathomradio/fathomlogger/blob/main/docs/roadmap.md#required-fault-injection-tests) with two independent laptops. Display the operator, club call and logging assistant separately. A second machine must commit a revision before it counts as a replica. Reconcile actual records even when counts agree. Never mount the live SQLite file on a shared drive.

## Field use and recovery

[Issue #13](https://github.com/fathomradio/fathom/issues/13)

Expose field readiness, GPS health and disconnected station status.

- Prepare offline maps, parks, roster, callsign and award data, station templates, recovery media and GPS checks before departure.
- Provide live totals, duplicate and band warnings, propagation and band conditions with source age, offline spotting queues with expiry, and per-device replication health.
- Run a disconnected activation and restore an encrypted backup on a spare laptop. Require device accounting, integrity checks, operator attribution and a validated club ADIF manifest before verified closeout.

Done in FathomLogger: a check of what this computer has and lacks before a trip (fathomlogger#149), and public spots that wait for a cluster and are sent only by a press (fathomlogger#150). The map shows grids, sky, rings and kept views without a network (fathomlogger#150). The station can tell the apps its grid square from a GPS receiver (`--gps-grid`, API 1.18). FathomLogger makes a recovery stick for a spare computer, checks it and reads it in (fathomlogger#210). Open: propagation and band conditions, which need a data source.

Before departure, download maps and catalogs and test the spare machine. In the field, join by QR and show per-operator totals, park-to-park contacts and outstanding devices. At teardown, flag missing logs, validate club and operator calls, and show the backup location. Allow partial recovery exports even when verification fails.

## Voice, contests and several transmitters

[Issue #14](https://github.com/fathomradio/fathom/issues/14)

Arbitrate transmit resources and route audio, antenna, amplifier and rotator requests.

- FathomVoice in Logger provides operator voice profiles, recorded exchanges, footswitch and keyboard or Stream Deck control, monitoring and contest macros. Make recording and local transcription optional with consent and retention controls.
- Model independent radios, band occupancy, SO2R, shared antennas, amplifiers, rotators and hardware interlocks. Require explicit local authorization and fail closed on stale ownership. Built for one computer in [several radios](station-api.md#several-radios): turns, bands, shared antennas and amplifiers, and a lost station that blocks the others. Built as well: [interlocks](station-api.md#interlocks) on the control lines of a serial port, and two computers that take turns over a null modem cable.
- Use simulated loads to test conflicting requests, stuck input, app crash and lease expiry. Verify each independent transmit path and physical interlock before field use.

The station owner executes authorized SSB playback and handles the local stop control. Logger associates optional recordings with the correct QSO and keeps speech recognition local. Test simultaneous voice, CW and digital requests against a shared antenna.

`fathom-voice` plays an operator's recorded messages and keys by voice, or while a key or a pedal is held, while an app keeps it armed, under the station's transmit lease. It can play a message on the operator's headphones as it is sent. With `--live` it sends what a paired device's microphone hears while its button is held. It was tested with a simulated radio and simulated sound cards. A first test into a dummy load, with a real sound card and microphone, is open.

The operator can stop every app's transmitting from the station panel. Tests with a simulated transmitter cover a link that fades while keyed, a stuck key, six apps that ask at once, an app that goes away, and commands that waited: none of them keys later. See `crates/fathom-stationd/tests/safety.rs`.

## Remote access and releases

[Issue #15](https://github.com/fathomradio/fathom/issues/15)

Own signed packages, remote access policy, plugin API and shared device interfaces for FathomSatellite.

- Start with a read-only mobile dashboard. Review remote permissions, revocation, audit, local override and loss-of-link behavior before permitting control. Keep remote transmit disabled by default.
- Ship selectable Windows, macOS and Linux installs and headless Pi packages. Include stable and testing channels, offline bundles, signed updates, compatibility checks and tested rollback.
- Publish a versioned plugin SDK and sample integration. Done with station API 1.23: [Plugins](plugins.md), a sample in `examples/plugin`, and tests against several API versions. Validate rotor limits and tuning requests with recorded passes supplied by FathomSatellite. Run a disconnected upgrade and recovery drill.

Begin with read-only mobile status. Preserve local authority on loss of the remote link. Offer one installer with selectable station services and apps, shared configuration and a compatibility check before changes. Exercise a plugin against two API versions and restore a pre-upgrade log before approving rollback.

### Field networks and remote stations

**Field Network.** Pair laptops on a local Wi-Fi or Ethernet network at a park or contest. No internet, VPN or account service is required. Scope replication to the activation. A lost coordinator must leave local logging available. On reconnect, reconcile stored records before declaring the log verified. Joining the log confers no radio privileges.

**Remote Station.** The operator provides connectivity to the shack. Document NetBird and Tailscale as examples, alongside WireGuard, ZeroTier or an existing private routed network. Fathom does not configure the VPN or require a specific provider, public port forwarding, Fathom relay, subscription or cloud account. Support a saved private address or hostname without relying on broadcast discovery.

Both modes use the station's device registry, authenticated encrypted sessions and versioned application messages. Keep network access off by default. Only the optional gateway may listen on an explicitly selected private interface and address after design review. If that interface disappears, stop serving it and never fall back to a wildcard address. Keep the station's own API, raw CAT and PTT, rigctld, modem host ports and internal IPC local.

1. **Pair.** The local operator approves an expiring invitation, verifies the device fingerprint and grants a named user access to specific stations. Network membership alone grants nothing. Audit grants, commands and revocation. Reject revoked devices even after reconnect.
2. **Observe.** Start with a read-only browser and mobile dashboard. Show station health, latency, audio freshness and connection state. Authorize receive audio, spectrum and waterfall streams separately from log access.
3. **Control.** After review, add mediated tuning and low-latency bidirectional audio. Require separate permission for station control, microphone audio and transmit. Keep remote transmit disabled by default. The exceptions are CW from a FathomCW listener's page, and [texts, recorded messages and a live microphone through the gateway](gateway-design.md#sending), each for a device the operator approved by itself. The local station owner enforces exclusive leases, hardware interlocks, a watchdog and immediate local override.
4. **Recover.** On link loss, revoke remote control, release transmit locally and discard queued commands, keying and microphone buffers. Reauthenticate before restoring permitted status streams. Require a new grant to control and a fresh explicit action to transmit. Never replay a transmit request.

**Release checks.** Run a field activation without internet or VPN. Separately exercise two operator-managed network providers, an unauthorized peer, interface removal, a revoked device and simulated link loss while keyed into a dummy load. Verify local release without a remote acknowledgement, continued local logging and zero automatic retransmissions of control commands.
