# FathomDigital roadmap

## Suite milestones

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
