# FathomModem roadmap

## Transfer recovery and link quality

Follow [the implementation issue](https://github.com/fathomradio/fathommodem/issues/37), [FathomMap](https://github.com/fathomradio/fathom/issues/27) and the [suite integration plan](https://github.com/fathomradio/fathom/issues/26). These features are planned.

1. **Report a transfer consistently.** Expose an opaque transfer ID, station, peer, direction, byte counts, retries, link quality, UTC and completion state through the versioned host API. Distinguish queued, transmitting, interrupted, received and verified states. A sender finishing a broadcast cannot infer that every receiver has the file.
2. **Resume safely.** Persist checkpoints against peer, file digest, length and transfer parameters. Verify the full file before reporting success. Reject a changed source or incompatible checkpoint. Let the operator explicitly resume or discard incomplete work. Test connected sessions and broadcast recovery separately.
3. **Serve other apps.** [Digital](https://github.com/fathomradio/fathomdigital/issues/16) owns FathomPacket, the file window and session history. Keep the transport headless. Preserve command, data, KISS and JSON ports 8300–8303. Document KISS frame types and limitations for AX.25 clients. Supply peer events to the station timeline and FathomMap consumers without guessing a position from a call. Keep message text and file contents out of activity events.

**Acceptance.** Use the channel simulator to interrupt a transfer, restart both endpoints and verify the final digest. Repeat with a changed file and duplicate resume requests. Confirm that closing the observing UI leaves the local session alone. Reconnect an older client and verify that it can still use the original ports.

## Feature-gap audit findings

Refs fathomradio/fathom#64. These findings come from comparing the modem with the published manuals and feature lists of established HF data modems and TNC transports. They are planning items only, and implementation waits for the maintainer to set priorities.

### Gaps

1. **Send extra parity on request (incremental-redundancy HARQ).** Connected sessions repeat a failed codeword bit for bit and combine the repeats. The rate-compatible LDPC family and the redundancy-version field already exist, but the link layer drops redundancy versions other than 0. Keep the failed codeword's soft values, ask for the next increment, combine and decode again, and fall back to a full repeat after the last increment. Require simulator gains on moderate and poor fading against repeats only, without loss on AWGN.
2. **Sign broadcasts started from `serve` or host clients.** `tx-file --key` signs a broadcast, but `serve` sends every broadcast unsigned, and no host request can ask for a signature. Add a key option for `serve` and a way for host clients to request signing, without logging or exposing the key.
3. **Use the 500 Hz and 2800 Hz profiles for live broadcasts and datagrams.** The receiver listens for every profile, and `tx-file --profile` can send on 500 Hz or 2800 Hz, but `serve` always transmits on 2300 Hz. Let `serve` and host clients choose the profile while keeping existing clients and ports compatible.
4. **Report receive audio level and channel-busy state to hosts.** The radio path holds a transmission while it hears another signal, but hosts are not told, and no receive level is reported. Add opt-in level reports (peak, average and a clipping flag) and channel-busy changes, keeping ports 8300–8303 compatible. Any display belongs to the client.

### Lower priority

5. **Compress the connected-session byte stream when it helps.** Broadcasts can be compressed, but connected sessions send the host's bytes as they are. Decide whether this fits on-air format version 3; if not, wait for the next format version. Content must stay readable by any receiver that follows the published format.
6. **Let the operator list trusted signing keys for received broadcasts.** The receiver reports whether a signature is valid for the key in the file, but not whether that key is known. Report signed by a known key, signed by an unknown key, signature invalid, or unsigned. Receiving must never depend on the list.

### Already planned

- Documenting KISS frame types and limitations is already planned in item 3 of [Transfer recovery and link quality](#transfer-recovery-and-link-quality). KISS frames currently go out as unacknowledged datagrams to every station, up to 357 bytes.

### Minor items pending a decision

- A two-tone test signal for setting the transmit drive level.
- Counting audio overruns on macOS and Windows, where dropped samples are not counted yet.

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
