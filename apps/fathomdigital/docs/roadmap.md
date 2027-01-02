# FathomDigital roadmap

## Where things stand

On 2027-01-01.

- **Built:** FathomDigital's part of [remote operation](https://github.com/fathomradio/fathom/issues/231), [scanning](https://github.com/fathomradio/fathom/issues/229), the [waterfall](https://github.com/fathomradio/fathom/issues/230) and [one suite](https://github.com/fathomradio/fathom/issues/233).
- **Built since then:** the small additions in [#16](https://github.com/fathomradio/fathomdigital/issues/16): notices of its own mail, reading a received form, the multi-tone kinds of Hell, and FAX480 pictures. The [index of the goals](https://github.com/fathomradio/fathom/issues/227) has all ten areas.
- **Built on 2026-12-30:** Olivia and Contestia (D024), MFSK4 to MFSK64 (D023), mode IDs (RSID, D008), MT63, JT65, JT9, JT4 and WSPR (D020) are read and sent. WSPR goes out once for each press, and keeps the latest from each station and band. Recordings of other programs were read for all of these. Nothing was tried with a radio. SSDV pictures in packets (D032) are shown and saved. AX.100 satellite frames (part of D031) are read, also in recorded passes.
- **Winlink, built on 2026-12-30:** messages with files, and position reports, over the internet, a packet TNC or FathomModem. Since 2027-01-01 also for several callsigns in one session, and between two stations by radio while one waits for a call. A list of gateways is left out, because it needs an access key from Winlink. The internet is off until the operator turns it on. No Winlink server and no radio was tried.
- **Built on 2026-12-31:** the telemetry, messages and pictures of AMSAT-EA's HADES satellites (the rest of D031), read in recorded passes. AMSAT-EA made them after the GENESIS satellites, which are no longer in orbit.
- **Built on 2027-01-01:** HamDRM digital pictures, read and sent on the command line and in the window, and checked in both directions against QSSTV. Signals of most other modes were exchanged with WSJT-X, JS8Call, fldigi and Dire Wolf on one computer, and the faults that showed are corrected ([what was compared](modes-roadmap.md#signals-of-other-programs)). Nothing was tried on the air.
- **Waits for a published description:** FST4, FST4W, MSK144, Q65, IFKP and 8PSK ([#16](https://github.com/fathomradio/fathomdigital/issues/16)).
- **Decided against on 2027-01-01:** FSQ, because its authors ask developers to contact them first.
- **Decided against for now:** slow-scan pictures that repeat by themselves.
- **Needs equipment:** [#57](https://github.com/fathomradio/fathomdigital/issues/57).

## FathomPacket and digital operation

Follow [the implementation issue](https://github.com/fathomradio/fathomdigital/issues/16), [FathomMap](https://github.com/fathomradio/fathom/issues/27) and the [suite integration plan](https://github.com/fathomradio/fathom/issues/26). Most of it is built and tested with made-up signals.

1. **Finish a complete contact.** Follow the [mode plan](modes-roadmap.md) for FT8, FT4, PSK31, RTTY, keyboard messaging and SSTV. Start receive-only with recorded signals. Show clock quality and require approval for scheduled exchanges. Cancel stale sends after a retune or reconnect. Receiving and supervised sending are built for all of these. Send a completed exchange to Logger with a stable ID and retain it locally until acknowledged. Log storage and ADIF stay with the logger repository.
2. **Build FathomPacket inside Digital.** Start with receive-only AX.25 frames from a compatible KISS TNC. Decode APRS positions, messages and status. Render reports on FathomMap with source, precision and age. Keep unknown positions in the station list. Add an offline inbox and outbox with separate queued, sent, acknowledged, expired and failed states.
3. **Add optional paths separately.** Require explicit setup for RF transmission, APRS-IS access, position sharing, gating and digipeating. Default all forwarding off. Respect path limits and duplicate suppression. Messages are in place: `fathomdigital mail` and the desktop window send one only when the operator asks. `fathomdigital winlink` and **Winlink** in the window exchange Winlink messages when the operator presses Connect or Wait for a call. A real account and a real gateway are still to be tried before claiming support. KISS framing alone does not establish over-the-air compatibility.
4. **Own the file transfer window.** Use [Modem transfer events](https://github.com/fathomradio/fathommodem/issues/37) for peer history, link quality, progress, pause, resume, cancellation and verified delivery. Show unsupported actions as unavailable. Keep received files local until the operator chooses where to save them. [`fathomdigital files`](files.md) does this on the command line, and the desktop window has the same actions and states under Files. Pause and resume need FathomModem's draft session format.
5. **FreeDV digital voice, both ways.** Done for the second version of the RADE waveform, on the command line and in the window: [mode plan](modes-roadmap.md#digital-voice), phase 10. Its signals were exchanged with the published program as files, so a real radio is a check in [#57](https://github.com/fathomradio/fathomdigital/issues/57). The LGPL GUI and the legacy-mode code were not used. Talking starts and ends with a press.
6. **Add keyboard transmit macros.** The command line has them (`fathomdigital macro`). The desktop window has them in the row under the waterfall. With the keyboard modes, offer saved messages that substitute station and contact fields, including callsign, report, name, grid, and time. A macro runs only when the operator triggers it. There is no automatic or scheduled sending.

**Acceptance.** Replay a packet capture offline with duplicate, delayed and malformed reports. Show one current marker and no network or radio output. Disconnect the TNC mid-message and preserve the pending item without replaying a transmit command. Recover an interrupted file and compare its contents. Deliver a completed digital contact to Logger twice and verify one stored contact.

## Decided additions

The [modes roadmap](modes-roadmap.md#decided-additions) lists what was decided on 2026-12-22 and what is done.

## Suite

Track the [digital operating acceptance checklist](operating-coverage.md) alongside these milestones. It expands the existing work into 56 independently reviewable requirements. The [suite index](https://github.com/fathomradio/fathom/issues/26) says where the open work of every app is.

The [suite roadmap](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md) has the state of each area and links to its issue.

Track [foundation adoption](https://github.com/fathomradio/fathomdigital/issues/5). The [modes roadmap](modes-roadmap.md) retains codec order and golden-vector requirements.

### Field and remote access

Follow the [suite gateway plan](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md#field-networks-and-remote-stations). Field events use a local network without internet or VPN. Remote operators supply their own private network, such as NetBird or Tailscale. Require explicit device and user permissions in both modes.

Keep timing and modulation at the radio. Stream permitted receive audio, waterfall and decoded text through the gateway. Require a fresh lease for remote transmit. Drop stale scheduled exchanges after disconnect while preserving completed contacts for Logger.
