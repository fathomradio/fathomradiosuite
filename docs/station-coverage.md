# Shared station and workspace coverage

[Roadmap](roadmap.md) · [Suite checklist](https://github.com/fathomradio/fathom/issues/46) · [Related work](https://github.com/fathomradio/fathom/issues/26)

Extend the station, shared UI and gateway. Keep low-latency polling outside the renderer. Route device access through one station owner and enforce opt-in network access, loopback defaults, explicit consent for location sharing and manual override. The [radio plan](fathomrig.md) governs promotion of native drivers.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

## Where the open rows stand

Sorted on 2026-12-24. The rows below have the details.

| State | Rows | Count |
| --- | --- | ---: |
| Done | F050 | 1 |
| Built, waits for a check with real equipment or services ([#7](https://github.com/fathomradio/fathom/issues/7)) | F003, F010, F020, F023, F028, F029, F030, F035, F037, F045, F046, F047, F049, F051, F009, F011, F040 | 17 |
| To build | F002, F005, F012, F004, F006, F007, F048, F008, F013, F014, F016, F021, F022, F026, F039, F031, F032, F036, F044 | 19 |
| Waits for a document, data, a license or a decision | F001, F042, F015, F017, F027, F033, F034, F018, F019, F024, F025, F038, F041, F043 | 14 |

**Built**

- F009, F011, F040: nothing is listed as open. Review them for a tick.

**To build**

- F002, F005, F012: set up a decoder step by step, totals that link to their lists, and choice of sound output, volume and sounds.
- F004, F006, F007, F048: panels that can be moved or detached, and one workspace with decodes, map, log and alerts.
- F008: a hint where a setting needs a restart.
- F013: a manual for FathomModem.
- F014: separate ports for named instances.
- F016: finding a screen from FathomLogger.
- F021, F022, F026, F039: settings for each radio: data sideband by band, connection details, data mode and keying method.
- F031: time from broadcast signals.
- F032, F036: choosing named streams in each app, and sound towards a network radio under the transmit lease.
- F044: an output for alerts, and spoken alerts in the other apps.

**Waits for a document**

- F001, F042: Windows and macOS computers, signing certificates, and more package kinds.
- F015: a signing key, for updates that install themselves.
- F017, F027, F033, F034: descriptions of the display protocols, GS-232 and SPID rotators, VBAN and G.711.
- F018, F019: a video encoder whose license fits.
- F024, F025: Icom's CI-V documents.
- F038: a separate safety review of transmitting with a PlutoSDR.
- F041: a decision about translations that nobody has checked.
- F043: a description of the other programs' settings files.

## Workspace and local operation

- [ ] **F001** Provide first-run and upgrade instructions, Windows x86 and x64 installation, universal macOS images and archives, Linux desktop and ARM packages and portable startup. Record unsupported legacy systems explicitly. Progress: Debian packages and portable archives of the station for x86-64, ARM64 and ARMv7 from [one script](../scripts/package.sh), with install and upgrade instructions. Unsupported: systems with a glibc before 2.31, ARMv6 (Raspberry Pi 1 and Zero), 32-bit x86. FathomDigital and FathomLogger build `.deb` and `.rpm` packages of their desktop apps for x86-64, tried on Ubuntu 24.04. Open: Windows, macOS, the desktop apps on ARM, a real Raspberry Pi.
- [ ] **F002** Guide initial station and decoder setup. Show active instance, frequency, band, mode, local or UTC clock, last counterpart, report, entity, distance and bearing.
- [ ] **F003** Show waiting, receive, decode, transmit, connected, closed and ignored states per radio and time since last message. Make source selection explicit. Progress: the station panel lists each decoder program with its dial, mode, whether it transmits, the time since its last message, and marks a quiet one. The panel lists each of [several radios](station-api.md#several-radios) with its state, dial, decoders and time since the last message. FathomCW, FathomDigital, FathomLogger and FathomSatellite list the radios and use the one the operator chooses, and never another one instead, tested with simulated radios. Open: real radios.
- [ ] **F004** Graph activity per band for the current mode and grid, optionally include neighbors, distinguish two reporting networks, show exact counts and detach the chart. Progress: FathomLogger shows a bar for each band with the number of stations spotted on it now, with those that the suite heard apart from other feeds, for the mode and feed that are chosen. When ticked, it also shows how many stations the receivers in the operator's grid square reported to PSK Reporter in the last 15 minutes. Open: the squares around it, and detaching the chart.
- [ ] **F005** Link heard calls, heard entities, QSO and QSL totals to their lists. Clear live history separately from unloading logs. Show active log restrictions and reload without deleting files.
- [ ] **F006** Allow panel hiding, left or right docking, section collapse, button rearrangement, resets, window toggles, focus and contextual alternate actions.
- [ ] **F007** Show timestamped station, decoder, alert, upload and error events. Support floating, docked and waterfall presentations with optional automatic opening on errors. Progress: the station panel shows the last 100 changes of apps, decoders, radio, transmitter, clock, audio and copies with their UTC time, and marks failures. The list can show only problems and can float over the page. A new problem comes up over the page until it is seen or over. Apps can add lines of their own, such as an alert or an upload, up to 50 of the 100. FathomLogger sends its spot alerts and how many contacts an upload service took or refused. Open: showing the list over a waterfall.
- [ ] **F008** Apply settings live where possible. Provide localized UI and restart cues, metric and imperial units, window styling, retro and seasonal palettes, high contrast, color-safe and night themes. Progress: 30 shared themes, among them high contrast, colour-safe, night, old equipment and seasons, and metric and imperial units in every app. Open: languages and restart cues.
- [ ] **F009** Provide printable shortcut discovery for every map layer, view memory, window, roster, alert script, log import, mute, tracking and offline action. Suppress action keys during editing and preserve clipboard shortcuts. Progress: FathomLogger has one list of its keys under **Help**, which can be printed, and its keys rest while a field is edited. A shared list for every app prints its keys and nothing else. Every app has it. The map package gives an app's layers the keys 1 to 9. FathomLogger uses them. FathomDigital and FathomSatellite have one layer or none to switch.
- [ ] **F010** Zoom and reset each window, restore position and size, and copy and save a main-window PNG in one action. Progress: shared controls and keys zoom a window from 50 to 200 % and keep the size, in every app with a window, and position and size are restored. Ctrl+Shift+S can copy and save a picture of the window through shared code. FathomDigital, FathomLogger and FathomCW do. Open: Windows and macOS.
- [ ] **F011** Disable network activity through one offline switch. Keep local logs, bundled geography, local radio and replay available and show which features need connectivity. Progress: FathomLogger has the switch under Settings, holds back every web request at one gate, keeps the choice for the next start and says what pauses and what goes on. FathomSatellite has the same switch under **Downloads**, for its lists and announcements. FathomCW asks only PSK Reporter and for new versions, FathomDigital only for new versions, each when that is on, and the other apps nothing. [What uses the internet](internet.md) lists every feature of the suite that needs it. Each app shows the list for itself.
- [ ] **F012** Select audio output, media volume, speech voice and speed and logged-contact sound. Warn on device changes and support global mute and preview.
- [ ] **F013** Provide searchable in-app help, persistent reading position, data-folder access, diagnostic messages, component versions and a redacted support report. Progress: the station panel saves a redacted report. FathomLogger has its manual inside the app with a search and the last reading position, its version, a button that shows the log's file, and a report that leaves out calls, names, grids, addresses, files and accounts. FathomDigital, FathomSDR, FathomSatellite and FathomCW have the same manual, search and position. FathomDigital, FathomSatellite and FathomSDR make the same report, and FathomCW has one of its own. Open: a manual for FathomModem, which has no window.
- [ ] **F014** Isolate settings, logs, ports, media and window state for named instances. Prevent accidental duplicate launches and offer console diagnostics. Progress: `fathom-instance` gives each named copy of an app its own folder and one window, and the station tells the copies of a decoder app apart. FathomDigital, FathomLogger and FathomCW use it. Open: ports.
- [ ] **F015** Offer update notification, manual download, optional background checks and install-and-restart with saved state and OS-compatible packages. Allow automatic downloads to be disabled. Progress: a shared part for the apps (`fathom-update`) asks for new versions once a day only when turned on, or on a button press, shows the files for this computer with their checksums, opens the page of a version, skips one, offers test versions and lists older ones. FathomCW, FathomDigital, FathomLogger and FathomSatellite show it in their settings. Open: install-and-restart, which needs a signing key.

## Casting and secondary displays

- [ ] **F016** Cast either the map or the roster to multiple displays. Discover, rescan, pair, select individually, stop all and optionally reconnect remembered targets. Progress: FathomLogger shows the map, the spot list, both or nothing on each accepted screen, through the web browser of a TV, tablet or second monitor. One switch stops all, and remembered screens return by themselves. Open: finding a screen from the logger instead of opening the page there, real TVs.
- [ ] **F017** Provide authenticated or explicitly trusted local display adapters for Cast, Roku, AirPlay and DLNA. Distinguish unsupported players and report preparation, connection errors, viewers and disconnects. Open: every adapter. Each needs a published protocol description, and a player to try it on.
- [ ] **F018** Publish optional HLS and MPEG-TS streams through the approved local gateway. Copy URLs, open playback, configure name, port and announcements, and stop publication on shutdown. Open: all of it. It needs a video encoder with a license the suite can take.
- [ ] **F019** Preserve and restore window dimensions, support fixed 16:9 output, hardware or software encoding, 1–30 fps and software resolutions from 480p to 4K. Progress: the page in FathomLogger fits itself to a screen from 480p to 4K and draws the map without pixels. Open: video.

## Station, radio and motion

- [ ] **F020** Manage named primary and linked secondary VFOs across multiple radios. Add, reorder, remove, connect and show status while keeping polling independent of redraws. Progress: up to eight named radios, each with its own station; order, remove, status, a dial that follows another radio, and starting and stopping one from the panel, tested with simulated radios. A [second dial](station-api.md#the-second-dial) of one radio is read, set and swapped. Open: real radios.
- [ ] **F021** Tune by digit, wheel, keyboard or direct entry and choose bands, frequency, mode, data sideband, offsets and forced VFO addressing. Preserve settings per radio. Progress: the panel keeps named frequencies, tunes to them and steps through them, and sets the clarifier and the antenna of a radio through `rigctld` ([more of the radio](station-api.md#more-of-the-radio)); and tunes by digit, wheel, arrow keys, direct entry, band and mode; tested with simulated radios. Open: data sideband by band, and settings per radio.
- [ ] **F022** Support rigctld, XML-RPC, serial CI-V and text CAT plus network radio control. Expose host, credentials, address, baud, explicit line settings and stable serial device identity.
- [ ] **F023** Handle dual-band main and sub receivers, band conflicts and safe restoration. Prevent swaps during transmit and restore the previous selection after a supervised operation. Progress: [the second dial](station-api.md#the-second-dial) is read, set and swapped, never during transmit, and the first VFO is selected again or the station does not key; tested with a simulated rigctld. Open: bands that a radio does not allow on both receivers beyond its own refusal, real dual-band radios.
- [ ] **F024** Request radio spectrum over CI-V or LAN with supported widths, rate checks and specific configuration guidance. Treat missing scope as recoverable.
- [ ] **F025** Route the IC-9700 12 kHz IF over USB or LAN as a named input. Maintain 10 kHz or 48 kHz processing as appropriate and restore audio on disable, disconnect or exit.
- [ ] **F026** Enforce one supervised keying lease, checking radio capabilities, hardware line conflicts and data-mode preferences. Require independent release on timeout, panic, signal and link loss. Progress: several radios on one computer take turns, or transmit together on separate bands with nothing shared when the operator allows it for both; a station lost while transmitting blocks the others. Two stations cannot use one port. Tested with simulated radios. Open: data-mode preferences, hardware interlocks and real radios.
- [ ] **F027** Support GS-232A/B, Easycomm II and SPID Rot2Prog serial framing, rotctld and UDP position feedback. Configure transport and azimuth and elevation limits before connecting. GS-232 and SPID wait for a published description.
- [ ] **F028** Aim from a roster, map or satellite track. Show measured and commanded angles, enforce mechanical limits and provide immediate operator stop. Progress: a pointing request from a map or roster is shown on the station panel with the angle now and the angle to turn to. The operator turns it once within the limits and can stop it. A satellite is followed under a lease. Open: a real rotator (#7).
- [ ] **F029** Read serial GPS position and UTC offline. Distinguish no data, no fix and a valid fix. Show coordinates, locator, altitude, clock error and receiver status. Progress: the station reads a serial receiver without a network, reports the clock error, the satellites and what is missing, and gives the locator to apps when the operator turns that on (API 1.18). Apps, other devices and reports never get the coordinates. The station panel shows coordinates and altitude after a press of **Show position**. Open: a real receiver (#7).
- [ ] **F030** Apply a stable GPS locator after boundary hysteresis, prevent decoder overrides while enabled and record position changes. Retain the last accepted location when disabled. Progress: the station holds a square until the receiver is ten seconds in another one and 50 m past the edge, and keeps the last one when the fix is lost. FathomLogger offers it for the station profile and keeps a record of the profile's grids with their time and source. Open: other apps, and a real receiver (#7).
- [ ] **F031** Compare GPS or broadcast UTC to system time. Offer explicit clock correction with permission prompts, latency warnings and a record of the result. Progress: the panel corrects the clock on Linux after one press and the system's password prompt, warns about late times and lists what was done. Open: broadcast time signals, Windows and macOS, and trying it with a receiver.

## Network audio and gateways

- [ ] **F032** Manage at least eight named input or output streams with discovery, enablement, status, sample rate, stereo and channel selection alongside sound devices. Progress: receive streams have names. Programs and the station panel list those that run, with program, kind and rate, and `fathom-netaudio` offers and reads them by name with a chosen channel. Open: choosing them in each app, stereo, and streams towards a transmitter.
- [ ] **F033** Receive and send VBAN streams by address, port and stream name. Validate matching formats and report missing senders. Waits for a published description.
- [ ] **F034** Support RTP audio with explicit format and multicast or unicast configuration, session discovery and optional announcements. Progress: `fathom-netaudio` receives and sends linear audio of 8, 16 and 24 bits to one computer or a group, reads and writes session descriptions, lists announced sessions and announces its own when asked ([network-audio.md](network-audio.md)). Open: compressed kinds such as G.711, which wait for a published description, trying IPv6 on a computer that has it, and trying it with other makers' equipment.
- [ ] **F035** Provide configurable simple TCP audio sources and sinks for compatible sound servers. Warn about unauthenticated transport and require trusted endpoints. Progress: `fathom-netaudio` reads from and writes to a sound server on a private network with 16-bit samples of a chosen rate, channel and octet order, connects again after a break or waits for a server that connects by itself, and warns. Open: trying it with real sound servers.
- [ ] **F036** Route network radio audio in both directions, compensate clock drift, flag gaps, recover from missing packets and explain firewall requirements. Progress: receive audio goes in and out over RTP and TCP. Gaps are counted and keep their length, clocks are compared without touching a sample, and the program says what a firewall must allow. Open: audio towards a transmitter, which needs the station's transmit lease, and a radio with a network sound port.
- [ ] **F037** Forward decoder datagrams to multiple named or numeric destinations, including companion clocks, dashboards and other instances. Prevent loops and expose last activity. Progress: the station sends copies of decoder reports to up to eight addresses or computer names on this computer or a private network, stops loops and shows the last activity (API 1.20). Open: a real clock or dashboard program (#7).

## Supervised transmit hardware

- [ ] **F038** Provide a separate station-owned output adapter for PlutoSDR and Pluto+ over USB or network. Require explicit gain, frequency and output review, supervised lease, watchdog and independent stop. Keep SDR receive-only.
- [ ] **F039** Support CAT, VOX, DTR, RTS and no-key selections where appropriate. Prevent conflicting control lines, restore prior VFO choices and release on cancellation or shutdown.

## Setup and recovery

- [ ] **F040** Set a standalone callsign, grid and elevation. Show which connected source supplies each override and fall back to the stored identity on disconnect. Progress: the station keeps the three on its panel and offers them to the apps of this computer (API 1.28). FathomLogger, FathomCW, FathomSatellite and FathomDigital offer them, and never replace a choice of their own by themselves.
- [ ] **F041** Target at least 13 interface languages including both Chinese scripts and at least 29 independently designed themes. Include OLED, reduced-color, monochrome and night options across all panels. Progress: the shared theme package has 29 drawn themes and the system's own, with high contrast, colour-safe, few colours, black for OLED, night, seasons and old equipment. A test measures the contrast of every text. Every app and the station panel have them. Open: the languages.
- [ ] **F042** Test release channels separately for current and legacy desktop systems, x86 and x64, ARM32 and ARM64. Offer installers, portable archives, disk images, Debian, RPM, APK, Arch and AppImage where supported. Track unsupported targets as gaps. Progress: the station's Debian packages and portable archives for x86-64, ARM64 and ARM32 were built and run on x86-64, the ARM ones under emulation with Debian 11's generation of glibc. Open: RPM, APK, Arch, AppImage, disk images, Windows, and tests on real ARM hardware.
- [ ] **F043** Import local decoder address and port after confirmation. Validate host resolution, reject forwarding back to the input and test a companion display updating its DX location and propagation view.
- [ ] **F044** Control speech pitch, speed, volume and phonetic spelling of calls and grids. Keep notifications away from transmit audio and show when an output has changed. Progress: FathomLogger has a choice of the computer's own voices, their speed, pitch and volume, and reads calls and grids letter by letter or as Alfa, Bravo, Charlie. Alerts rest while speaking keys the radio, and a notice tells of a sound output that came or went. Open: choosing the output for alerts, and the other apps.
- [ ] **F045** Support eight ordered VFO slots, link dependent VFOs, prevent conflicting serial selection and changes while connected and clear dependent decoder bindings on removal. Progress: eight ordered radios, linked dials, a port or address belongs to one station and cannot change while it runs, and decoders end with their station. Open: real radios, serial ports on Windows and macOS.
- [ ] **F046** Use a short adaptive jitter buffer and silence of matching duration for missing numbered packets. Test sample continuity and image geometry with unequal clocks. Progress: the wait for a missing packet follows the measured jitter between 20 and 250 ms, and lost ones become silence of their length. Tests cover five minutes with clocks 120 ppm apart without a changed sample. A generated Robot 36 picture kept its shape through a relay that delayed packets by up to 45 ms and dropped 1 in 100. Open: a real network.
- [ ] **F047** Read NMEA passively, debounce locator changes for about ten seconds and require fresh authorization for every time adjustment. Refuse gross date errors. Progress: the receiver is only read, the locator changes after ten seconds, the clock is never set, and dates a day or more apart are named. Open: a real receiver (#7).

## Service continuity

- [ ] **F048** Keep live decodes, map, local log, confirmation progress, alerts and operating context accessible as one workspace. Support field startup without an account or internet and recover after service outages.
- [ ] **F049** Route individual service permissions through a single connectivity control. Disable background traffic and refresh source status on reconnect without re-sending observations. Progress: in FathomLogger the offline switch pauses each service without changing its own setting, and waiting contacts are sent once when it is back. FathomSatellite does the same for its lists. Open: a check with real services.
- [x] **F050** Choose signed or 0–360 degree azimuth, overlap and stop positions. Test shortest safe turns, impossible targets, elevation clipping and missing feedback. Done with a simulated rotator. A real one is in #7.
- [ ] **F051** Calibrate serial time delay against known UTC, retain the correction and display uncertainty before any user-approved clock adjustment. Progress: the panel measures the delay while the network keeps the clock right, and `--gps-delay-ms` keeps it. Open: trying it with a receiver.

## Acceptance exercise

Use two fake radios, a stale device and a slow display. Reject an out-of-limits aim, interrupt the stream, then revoke access. Check that UI recovery never replays an equipment command. Disable networking, restart and verify no connection attempts, including discovery and updates.
