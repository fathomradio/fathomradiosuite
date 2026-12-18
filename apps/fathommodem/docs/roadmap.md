# FathomModem roadmap

## Suite milestones

The [suite roadmap](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md) sets the integration order. These are planned outcomes. Each wave links to its acceptance checklist.

Track [foundation adoption](https://github.com/fathomradio/fathommodem/issues/22). Preserve loopback command, data, KISS and JSON ports 8300–8303. Digital owns operator messaging.

| Wave | FathomModem deliverable |
| --- | --- |
| [4 · Adopt the shared foundation across all four apps](https://github.com/fathomradio/fathom/issues/10) | Compare PTT ownership and watchdog behavior before adopting shared rig, audio, DSP, FEC and station IPC. Preserve headless operation. |
| [5 · Validate station ownership, passive receive and Pi 5 performance](https://github.com/fathomradio/fathom/issues/7) | Simulate fading, disconnects, rejected key requests and watchdog expiry. Record throughput and Pi CPU use. |
| [6 · Unify station configuration, discovery and diagnostics](https://github.com/fathomradio/fathom/issues/11) | Report link state, audio device and transmit ownership through the shared diagnostics interface. |
| [7 · Make multi-operator logging durable across computers](https://github.com/fathomradio/fathom/issues/12) | Keep radio sessions independent of log replication. A logger disconnect must not restart a transfer or key the radio. |
| [8 · Deliver POTA Field Mode and disaster recovery](https://github.com/fathomradio/fathom/issues/13) | Exercise disconnected file delivery with loss and retries. Report incomplete transfers explicitly. |
| [9 · Coordinate voice, contests and multiple transmitters](https://github.com/fathomradio/fathom/issues/14) | Respect exclusive antenna and amplifier leases. Test refusal, expiry and release on disconnect with simulated loads. |
| [10 · Ship remote access, mobile operation and unified releases](https://github.com/fathomradio/fathom/issues/15) | Publish host protocol compatibility and test headless upgrades with an interrupted transfer. |

### Field and remote access

Follow the [suite gateway plan](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md#field-networks-and-remote-stations). Field events use a local network without internet or VPN. Remote operators supply their own private network, such as NetBird or Tailscale. Require explicit device and user permissions in both modes.

Expose authorized session health through the gateway. Keep command, data, KISS and JSON ports 8300–8303 local. Never tunnel raw host commands. Test that a lost observer leaves a local transfer alone and a revoked remote transmit lease stops its own transmission.
