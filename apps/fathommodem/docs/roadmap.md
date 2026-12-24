# FathomModem roadmap

## Where things stand

On 2026-12-24.

- **To build:** nothing. Extra parity on request was measured and left out.
- **Needs radios:** a trial of version 4 of the on-air format, and the other checks in [#78](https://github.com/fathomradio/fathommodem/issues/78). Until then version 3 stays the default.

## Transfer recovery and link quality

Follow [the implementation issue](https://github.com/fathomradio/fathommodem/issues/37), [FathomMap](https://github.com/fathomradio/fathom/issues/27) and the [suite integration plan](https://github.com/fathomradio/fathom/issues/26). These features are built and tested on the channel simulator. A trial of version 4 on the air is left.

1. **Report a transfer consistently.** Expose an opaque transfer ID, station, peer, direction, byte counts, retries, link quality, UTC and completion state through the versioned host API. Distinguish queued, transmitting, interrupted, received and verified states. A sender finishing a broadcast cannot infer that every receiver has the file.
2. **Resume safely.** Persist checkpoints against peer, file digest, length and transfer parameters. Verify the full file before reporting success. Reject a changed source or incompatible checkpoint. Let the operator explicitly resume or discard incomplete work. Test connected sessions and broadcast recovery separately. Done for received broadcasts: `serve --save-broadcasts`, and `saved`, `resume` and `discard` in the native API. Connected sessions: done in the link layer and the simulator with a [draft of on-air version 4](on-air-format-v4.md), tested by interrupting, restarting both ends, changed content and repeated requests. Hosts use it with `serve --save-sessions` and `connect`, `saved`, `resume` and `discard` in the native API. Open: a trial on the air.
3. **Serve other apps.** [Digital](https://github.com/fathomradio/fathomdigital/issues/16) owns FathomPacket, the file window and session history. Keep the transport headless. Preserve command, data, KISS and JSON ports 8300–8303. KISS frame types and limitations for AX.25 clients are [documented](kiss.md). Supply peer events to the station timeline and FathomMap consumers without guessing a position from a call. Keep message text and file contents out of activity events. Done: FathomDigital tells the station how each transfer goes (station API 1.10), without its window, and FathomLogger shows it in Activity when the operator keeps reports. A notice has the file's name, size and the other station's call, and no position.

**Acceptance.** Use the channel simulator to interrupt a transfer, restart both endpoints and verify the final digest. Repeat with a changed file and duplicate resume requests. Confirm that closing the observing UI leaves the local session alone. Reconnect an older client and verify that it can still use the original ports.

## Feature-gap audit findings

Refs fathomradio/fathom#64. These findings come from comparing the modem with the published manuals and feature lists of established HF data modems and TNC transports. The maintainer approved the remaining items on 2026-12-22.

On-air format version 4 will carry resumable connected sessions, extra parity on request and session compression. The [draft](on-air-format-v4.md) has resumable sessions, tested in the simulator. Version 3 stays frozen and stays the default. Extra parity and compression go in only if the simulator shows a gain. Extra parity did not (gap 1); compression did (gap 5).

### Gaps

1. **Send extra parity on request (incremental-redundancy HARQ).** Connected sessions repeat a failed codeword bit for bit and combine the repeats. The rate-compatible LDPC family and the redundancy-version field already exist, but the link layer drops redundancy versions other than 0. Keep the failed codeword's soft values, ask for the next increment, combine and decode again, and fall back to a full repeat after the last increment. Require simulator gains on moderate and poor fading against repeats only, without loss on AWGN. Measured, and left out for now: see below.
2. **Sign broadcasts started from `serve` or host clients.** Done: `serve --key`, and `sign` in the native `broadcast` request.
3. **Use the 500 Hz and 2800 Hz profiles for live broadcasts and datagrams.** Done: `serve --broadcast-profile`, and `bandwidth_hz` in native requests.
4. **Report receive audio level and channel-busy state to hosts.** Done: the native `monitor` request.

   **What the simulator showed.** A codeword that fails once costs one more slot either way, so extra parity can only save those that fail again. In 30 kB transfers, ten seeds each, that was this share of all codewords received:

   | Channel | 5 dB | 11 dB | 17 dB |
   |---|---|---|---|
   | good | 4.4 % | 0.9 % | 0.2 % |
   | moderate | 2.1 % | 0.8 % | 0.4 % |
   | poor | 1.3 % | 0.2 % | 0.6 % |

   That is the most it could save, before the cost: a frame has one redundancy version, so extra parity needs frames of its own, each with a preamble and header. This was measured with today's choice of modes, which keeps most codewords from failing. Extra parity decodes 1.4 to 3.5 dB lower than a repeat, so it could still pay for a rate control that picks faster modes and expects failures. Take it up again only together with that.

### Lower priority

5. **Compress the connected-session byte stream when it helps.** Broadcasts can be compressed, but connected sessions send the host's bytes as they are. Done for resumable sessions, in the draft of version 4. Content stays readable by any receiver that follows the published format. In the simulator, 20 kB took this long on average, handshake included, six seeds each:

   | Contents | Version 3, moderate, 8 dB | Version 4, moderate, 8 dB | Version 3, AWGN, 20 dB | Version 4, AWGN, 20 dB |
   |---|---|---|---|---|
   | English text | 185 s | 88 s | 51 s | 30 s |
   | ADIF log | 184 s | 21 s | 51 s | 12 s |
   | Random bytes | 181 s | 184 s | 51 s | 51 s |

   Mail that is already compressed gains nothing, like the random bytes.
6. **Let the operator list trusted signing keys for received broadcasts.** Done: `--known-keys` in `serve` and `rx`.

### Already planned

- KISS frame types and limitations: done, see [the KISS port](kiss.md).

### Minor items, approved

- A two-tone test signal for setting the transmit drive level: done as `fathommodem two-tone`. It has not been tried with a radio.
- Counting audio overruns on macOS and Windows: done. Each loss is logged with the count. It compiles for Windows and has not been run on either system.

## Suite milestones

The [suite roadmap](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md) sets the integration order. Waves 4 and 6 are finished. Each wave links to its acceptance checklist.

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
