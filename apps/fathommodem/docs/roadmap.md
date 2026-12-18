# FathomModem roadmap

## Transfer recovery and link quality

Follow [the implementation issue](https://github.com/fathomradio/fathommodem/issues/37), [FathomMap](https://github.com/fathomradio/fathom/issues/27) and the [suite integration plan](https://github.com/fathomradio/fathom/issues/26). These features are planned.

1. **Report a transfer consistently.** Expose an opaque transfer ID, station, peer, direction, byte counts, retries, link quality, UTC and completion state through the versioned host API. Distinguish queued, transmitting, interrupted, received and verified states. A sender finishing a broadcast cannot infer that every receiver has the file.
2. **Resume safely.** Persist checkpoints against peer, file digest, length and transfer parameters. Verify the full file before reporting success. Reject a changed source or incompatible checkpoint. Let the operator explicitly resume or discard incomplete work. Test connected sessions and broadcast recovery separately.
3. **Serve other apps.** [Digital](https://github.com/fathomradio/fathomdigital/issues/16) owns FathomPacket, the file window and session history. Keep the transport headless. Preserve command, data, KISS and JSON ports 8300–8303. Document KISS frame types and limitations for AX.25 clients. Supply peer events to the station timeline and FathomMap consumers without guessing a position from a call. Keep message text and file contents out of activity events.

**Acceptance.** Use the channel simulator to interrupt a transfer, restart both endpoints and verify the final digest. Repeat with a changed file and duplicate resume requests. Confirm that closing the observing UI leaves the local session alone. Reconnect an older client and verify that it can still use the original ports.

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
