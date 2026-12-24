# Shared station and workspace coverage

[Roadmap](roadmap.md) · [Suite checklist](https://github.com/fathomradio/fathom/issues/46) · [Related work](https://github.com/fathomradio/fathom/issues/26)

Extend the station, shared UI and gateway. Keep low-latency polling outside the renderer. Route device access through one station owner and enforce opt-in network access, loopback defaults, explicit consent for location sharing and manual override. The [radio plan](fathomrig.md) governs promotion of native drivers.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

## Workspace and local operation

- [ ] **F001** Provide first-run and upgrade instructions, Windows x86 and x64 installation, universal macOS images and archives, Linux desktop and ARM packages and portable startup. Record unsupported legacy systems explicitly.
- [ ] **F002** Guide initial station and decoder setup. Show active instance, frequency, band, mode, local or UTC clock, last counterpart, report, entity, distance and bearing.
- [ ] **F003** Show waiting, receive, decode, transmit, connected, closed and ignored states per radio and time since last message. Make source selection explicit. Progress: the station panel lists each decoder program with its dial, mode, whether it transmits, the time since its last message, and marks a quiet one. Open: the state for each of several radios, and choosing a source.
- [ ] **F004** Graph activity per band for the current mode and grid, optionally include neighbors, distinguish two reporting networks, show exact counts and detach the chart. Progress: FathomLogger shows a bar for each band with the number of stations spotted on it now, with those that the suite heard apart from other feeds, for the mode and feed that are chosen. When ticked, it also shows how many stations the receivers in the operator's grid square reported to PSK Reporter in the last 15 minutes. Open: the squares around it, and detaching the chart.
- [ ] **F005** Link heard calls, heard entities, QSO and QSL totals to their lists. Clear live history separately from unloading logs. Show active log restrictions and reload without deleting files.
- [ ] **F006** Allow panel hiding, left or right docking, section collapse, button rearrangement, resets, window toggles, focus and contextual alternate actions.
- [ ] **F007** Show timestamped station, decoder, alert, upload and error events. Support floating, docked and waterfall presentations with optional automatic opening on errors. Progress: the station panel shows the last 100 changes of apps, decoders, radio, transmitter, clock, audio and copies with their UTC time, and marks failures. The list can show only problems and can float over the page. A new problem comes up over the page until it is seen or over. Open: alerts and uploads one by one.
- [ ] **F008** Apply settings live where possible. Provide localized UI and restart cues, metric and imperial units, window styling, retro and seasonal palettes, high contrast, color-safe and night themes.
- [ ] **F009** Provide printable shortcut discovery for every map layer, view memory, window, roster, alert script, log import, mute, tracking and offline action. Suppress action keys during editing and preserve clipboard shortcuts. Progress: FathomLogger has one list of its keys under **Help**, which can be printed, and its keys rest while a field is edited. Open: keys for the map's layers and the other apps.
- [ ] **F010** Zoom and reset each window, restore position and size, and copy and save a main-window PNG in one action.
- [ ] **F011** Disable network activity through one offline switch. Keep local logs, bundled geography, local radio and replay available and show which features need connectivity. Progress: FathomLogger has the switch under Settings, holds back every web request at one gate, keeps the choice for the next start and says what pauses and what goes on. FathomSatellite has the same switch under **Downloads**, for its lists and announcements. FathomCW asks only PSK Reporter, when that is on, and the other apps nothing. [What uses the internet](internet.md) lists every feature of the suite that needs it. Open: that list inside the apps.
- [ ] **F012** Select audio output, media volume, speech voice and speed and logged-contact sound. Warn on device changes and support global mute and preview.
- [ ] **F013** Provide searchable in-app help, persistent reading position, data-folder access, diagnostic messages, component versions and a redacted support report. Progress: the station panel saves a redacted report. FathomLogger has its manual inside the app with a search and the last reading position, its version, a button that shows the log's file, and a report that leaves out calls, names, grids, addresses, files and accounts. FathomDigital, FathomSDR, FathomSatellite and FathomCW have the same manual, search and position. FathomDigital, FathomSatellite and FathomSDR make the same report, and FathomCW has one of its own. Open: a manual for FathomModem, which has no window.
- [ ] **F014** Isolate settings, logs, ports, media and window state for named instances. Prevent accidental duplicate launches and offer console diagnostics.
- [ ] **F015** Offer update notification, manual download, optional background checks and install-and-restart with saved state and OS-compatible packages. Allow automatic downloads to be disabled.

## Casting and secondary displays

- [ ] **F016** Cast either the map or the roster to multiple displays. Discover, rescan, pair, select individually, stop all and optionally reconnect remembered targets.
- [ ] **F017** Provide authenticated or explicitly trusted local display adapters for Cast, Roku, AirPlay and DLNA. Distinguish unsupported players and report preparation, connection errors, viewers and disconnects.
- [ ] **F018** Publish optional HLS and MPEG-TS streams through the approved local gateway. Copy URLs, open playback, configure name, port and announcements, and stop publication on shutdown.
- [ ] **F019** Preserve and restore window dimensions, support fixed 16:9 output, hardware or software encoding, 1–30 fps and software resolutions from 480p to 4K.

## Station, radio and motion

- [ ] **F020** Manage named primary and linked secondary VFOs across multiple radios. Add, reorder, remove, connect and show status while keeping polling independent of redraws.
- [ ] **F021** Tune by digit, wheel, keyboard or direct entry and choose bands, frequency, mode, data sideband, offsets and forced VFO addressing. Preserve settings per radio.
- [ ] **F022** Support rigctld, XML-RPC, serial CI-V and text CAT plus network radio control. Expose host, credentials, address, baud, explicit line settings and stable serial device identity.
- [ ] **F023** Handle dual-band main and sub receivers, band conflicts and safe restoration. Prevent swaps during transmit and restore the previous selection after a supervised operation.
- [ ] **F024** Request radio spectrum over CI-V or LAN with supported widths, rate checks and specific configuration guidance. Treat missing scope as recoverable.
- [ ] **F025** Route the IC-9700 12 kHz IF over USB or LAN as a named input. Maintain 10 kHz or 48 kHz processing as appropriate and restore audio on disable, disconnect or exit.
- [ ] **F026** Enforce one supervised keying lease, checking radio capabilities, hardware line conflicts and data-mode preferences. Require independent release on timeout, panic, signal and link loss.
- [ ] **F027** Support GS-232A/B, Easycomm II and SPID Rot2Prog serial framing, rotctld and UDP position feedback. Configure transport and azimuth and elevation limits before connecting. GS-232 and SPID wait for a published description.
- [ ] **F028** Aim from a roster, map or satellite track. Show measured and commanded angles, enforce mechanical limits and provide immediate operator stop. Progress: a pointing request from a map or roster is shown on the station panel with the angle now and the angle to turn to. The operator turns it once within the limits and can stop it. A satellite is followed under a lease. Open: a real rotator (#7).
- [ ] **F029** Read serial GPS position and UTC offline. Distinguish no data, no fix and a valid fix. Show coordinates, locator, altitude, clock error and receiver status. Progress: the station reads a serial receiver without a network, reports the clock error, the satellites and what is missing, and gives the locator to apps when the operator turns that on (API 1.18). Apps, other devices and reports never get the coordinates. The station panel shows coordinates and altitude after a press of **Show position**. Open: a real receiver (#7).
- [ ] **F030** Apply a stable GPS locator after boundary hysteresis, prevent decoder overrides while enabled and record position changes. Retain the last accepted location when disabled. Progress: the station holds a square until the receiver is ten seconds in another one and 50 m past the edge, and keeps the last one when the fix is lost. FathomLogger offers it for the station profile and keeps a record of the profile's grids with their time and source. Open: other apps, and a real receiver (#7).
- [ ] **F031** Compare GPS or broadcast UTC to system time. Offer explicit clock correction with permission prompts, latency warnings and a record of the result.

## Network audio and gateways

- [ ] **F032** Manage at least eight named input or output streams with discovery, enablement, status, sample rate, stereo and channel selection alongside sound devices.
- [ ] **F033** Receive and send VBAN streams by address, port and stream name. Validate matching formats and report missing senders. Waits for a published description.
- [ ] **F034** Support RTP audio with explicit format and multicast or unicast configuration, session discovery and optional announcements. Progress: `fathom-netaudio` receives and sends linear audio of 8, 16 and 24 bits to one computer or a group, reads and writes session descriptions, lists announced sessions and announces its own when asked ([network-audio.md](network-audio.md)). Open: compressed kinds such as G.711, which wait for a published description, IPv6, and trying it with other makers' equipment.
- [ ] **F035** Provide configurable simple TCP audio sources and sinks for compatible sound servers. Warn about unauthenticated transport and require trusted endpoints. Progress: `fathom-netaudio` reads from and writes to a sound server on a private network with 16-bit samples of a chosen rate, channel and octet order, connects again after a break or waits for a server that connects by itself, and warns. Open: trying it with real sound servers.
- [ ] **F036** Route network radio audio in both directions, compensate clock drift, flag gaps, recover from missing packets and explain firewall requirements. Progress: receive audio goes in and out over RTP and TCP. Gaps are counted and keep their length, clocks are compared without touching a sample, and the program says what a firewall must allow. Open: audio towards a transmitter, which needs the station's transmit lease, and a radio with a network sound port.
- [ ] **F037** Forward decoder datagrams to multiple named or numeric destinations, including companion clocks, dashboards and other instances. Prevent loops and expose last activity. Progress: the station sends copies of decoder reports to up to eight addresses or computer names on this computer or a private network, stops loops and shows the last activity (API 1.20). Open: a real clock or dashboard program (#7).

## Supervised transmit hardware

- [ ] **F038** Provide a separate station-owned output adapter for PlutoSDR and Pluto+ over USB or network. Require explicit gain, frequency and output review, supervised lease, watchdog and independent stop. Keep SDR receive-only.
- [ ] **F039** Support CAT, VOX, DTR, RTS and no-key selections where appropriate. Prevent conflicting control lines, restore prior VFO choices and release on cancellation or shutdown.

## Setup and recovery

- [ ] **F040** Set a standalone callsign, grid and elevation. Show which connected source supplies each override and fall back to the stored identity on disconnect.
- [ ] **F041** Target at least 13 interface languages including both Chinese scripts and at least 29 independently designed themes. Include OLED, reduced-color, monochrome and night options across all panels.
- [ ] **F042** Test release channels separately for current and legacy desktop systems, x86 and x64, ARM32 and ARM64. Offer installers, portable archives, disk images, Debian, RPM, APK, Arch and AppImage where supported. Track unsupported targets as gaps.
- [ ] **F043** Import local decoder address and port after confirmation. Validate host resolution, reject forwarding back to the input and test a companion display updating its DX location and propagation view.
- [ ] **F044** Control speech pitch, speed, volume and phonetic spelling of calls and grids. Keep notifications away from transmit audio and show when an output has changed. Progress: FathomLogger has a choice of the computer's own voices, their speed, pitch and volume, and reads calls and grids letter by letter or as Alfa, Bravo, Charlie. Alerts rest while speaking keys the radio, and a notice tells of a sound output that came or went. Open: choosing the output for alerts, and the other apps.
- [ ] **F045** Support eight ordered VFO slots, link dependent VFOs, prevent conflicting serial selection and changes while connected and clear dependent decoder bindings on removal.
- [ ] **F046** Use a short adaptive jitter buffer and silence of matching duration for missing numbered packets. Test sample continuity and image geometry with unequal clocks. Progress: the wait for a missing packet follows the measured jitter between 20 and 250 ms, and lost ones become silence of their length. Tests cover five minutes with clocks 120 ppm apart without a changed sample. A generated Robot 36 picture kept its shape through a relay that delayed packets by up to 45 ms and dropped 1 in 100. Open: a real network.
- [ ] **F047** Read NMEA passively, debounce locator changes for about ten seconds and require fresh authorization for every time adjustment. Refuse gross date errors. Progress: the receiver is only read, the locator changes after ten seconds, the clock is never set, and dates a day or more apart are named. Open: a real receiver (#7).

## Service continuity

- [ ] **F048** Keep live decodes, map, local log, confirmation progress, alerts and operating context accessible as one workspace. Support field startup without an account or internet and recover after service outages.
- [ ] **F049** Route individual service permissions through a single connectivity control. Disable background traffic and refresh source status on reconnect without re-sending observations. Progress: in FathomLogger the offline switch pauses each service without changing its own setting, and waiting contacts are sent once when it is back. FathomSatellite does the same for its lists. Open: a check with real services.
- [x] **F050** Choose signed or 0–360 degree azimuth, overlap and stop positions. Test shortest safe turns, impossible targets, elevation clipping and missing feedback. Done with a simulated rotator. A real one is in #7.
- [ ] **F051** Calibrate serial time delay against known UTC, retain the correction and display uncertainty before any user-approved clock adjustment.

## Acceptance exercise

Use two fake radios, a stale device and a slow display. Reject an out-of-limits aim, interrupt the stream, then revoke access. Check that UI recovery never replays an equipment command. Disable networking, restart and verify no connection attempts, including discovery and updates.
