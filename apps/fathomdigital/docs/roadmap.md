# FathomDigital roadmap

## FathomPacket and digital operation

Follow [the implementation issue](https://github.com/fathomradio/fathomdigital/issues/16), [FathomMap](https://github.com/fathomradio/fathom/issues/27) and the [suite integration plan](https://github.com/fathomradio/fathom/issues/26). These features are planned.

1. **Finish a complete contact.** Follow the [mode plan](modes-roadmap.md) for FT8, FT4, PSK31, RTTY, keyboard messaging and SSTV. Start receive-only with recorded signals. Show clock quality and require approval for scheduled exchanges. Cancel stale sends after a retune or reconnect. Send a completed exchange to Logger with a stable ID and retain it locally until acknowledged. Log storage and ADIF stay with the logger repository.
2. **Build FathomPacket inside Digital.** Start with receive-only AX.25 frames from a compatible KISS TNC. Decode APRS positions, messages and status. Render reports on FathomMap with source, precision and age. Keep unknown positions in the station list. Add an offline inbox and outbox with separate queued, sent, acknowledged, expired and failed states.
3. **Add optional paths separately.** Require explicit setup for RF transmission, APRS-IS access, position sharing, gating and digipeating. Default all forwarding off. Respect path limits and duplicate suppression. Messages are in place: `fathomdigital mail` sends one only when the operator asks. Evaluate Winlink-compatible clients through documented interfaces and verify interoperability before claiming support. KISS framing alone does not establish over-the-air compatibility.
4. **Own the file transfer window.** Use [Modem transfer events](https://github.com/fathomradio/fathommodem/issues/37) for peer history, link quality, progress, pause, resume, cancellation and verified delivery. Show unsupported actions as unavailable. Keep received files local until the operator chooses where to save them.
5. **Plan FreeDV digital voice, receive first.** The contributor guide already assigns digital voice to this repository. Follow the [mode plan](modes-roadmap.md) inventory row and phase 10. Write the codec only from the BSD-2-Clause RADE codec or from published descriptions. The LGPL GUI and the legacy-mode code are not inputs. Start with recorded signals and leave the radio unkeyed. Transmit waits until receive has a golden vector and an operator-started transmit path exists.
6. **Add keyboard transmit macros.** The command line has them (`fathomdigital macro`). The composer in the desktop shell is next. With the keyboard modes, offer saved messages that substitute station and contact fields, including callsign, report, name, grid, and time. A macro runs only when the operator triggers it. There is no automatic or scheduled sending.

**Acceptance.** Replay a packet capture offline with duplicate, delayed and malformed reports. Show one current marker and no network or radio output. Disconnect the TNC mid-message and preserve the pending item without replaying a transmit command. Recover an interrupted file and compare its contents. Deliver a completed digital contact to Logger twice and verify one stored contact.

## Pending decisions

These items are not planned work. They stay held until the maintainer decides. A mode still needs a public specification before it can enter the catalog.

- Outbound logging of completed contacts to outside loggers over the widely used weak-signal decoder UDP logging protocol. Ownership is undecided. The question overlaps the logger repository's L006 to L008. Log storage and ADIF stay with the logger repository.
- Throb and ThrobX keyboard modes, and SSTV FSKID callsign identification.
- FT contest message formats and Fox/Hound.
- EME Doppler tracking.
- RX/TX text capture.
- Winlink position reports.
- Structured message forms.
- Split operation.

## Suite milestones

Track the [digital operating acceptance checklist](operating-coverage.md) alongside these milestones. It expands the existing work into 56 independently reviewable requirements. [Suite tracking](https://github.com/fathomradio/fathom/issues/46) records cross-app results.

The [suite roadmap](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md) sets the integration order. These are planned outcomes. Each wave links to its acceptance checklist.

Track [foundation adoption](https://github.com/fathomradio/fathomdigital/issues/5). The [modes roadmap](modes-roadmap.md) retains codec order and golden-vector requirements.

| Wave | FathomDigital deliverable |
| --- | --- |
| [4 · Adopt the shared foundation across all four apps](https://github.com/fathomradio/fathom/issues/10) | Reuse shared audio, rig, DSP, FEC, callsigns and UI. Preserve hard-bit validation, golden vectors and the modem host interface. |
| [5 · Validate station ownership, passive receive and Pi 5 performance](https://github.com/fathomradio/fathom/issues/7) | Replay weak signals and audio disconnects. Measure decode latency, CPU and missed cycles on the Pi. |
| [6 · Unify station configuration, discovery and diagnostics](https://github.com/fathomradio/fathom/issues/11) | Show GPS or system clock offset, source age and selected radio. Warn before time-sensitive operation when clock quality is unknown. |
| [7 · Make multi-operator logging durable across computers](https://github.com/fathomradio/fathom/issues/12) | Attach a stable contact ID, position and UTC to completed digital exchanges. Test delayed delivery across an operator change. |
| [8 · Deliver POTA Field Mode and disaster recovery](https://github.com/fathomradio/fathom/issues/13) | Keep local messaging available offline. Distinguish queued messages from acknowledged delivery. |
| [9 · Coordinate voice, contests and multiple transmitters](https://github.com/fathomradio/fathom/issues/14) | Request transmit leases for timed exchanges. Cancel stale transmissions after a band or operator change. |
| [10 · Ship remote access, mobile operation and unified releases](https://github.com/fathomradio/fathom/issues/15) | Test permission-scoped remote status, offline installation and compatible modem versions. |

### Field and remote access

Follow the [suite gateway plan](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md#field-networks-and-remote-stations). Field events use a local network without internet or VPN. Remote operators supply their own private network, such as NetBird or Tailscale. Require explicit device and user permissions in both modes.

Keep timing and modulation at the radio. Stream permitted receive audio, waterfall and decoded text through the gateway. Require a fresh lease for remote transmit. Drop stale scheduled exchanges after disconnect while preserving completed contacts for Logger.
