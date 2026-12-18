# Fathom suite roadmap

**A contact must survive a network outage, a coordinator crash or the loss of another application.** Save locally first. Show when only one copy exists. Require evidence from stored records before declaring a log synchronized.

Waves 4–10 are integration milestones following the shared crates, UI and station bus. Work can overlap. Close a wave only after the linked tracker contains tested versions, reproducible results and outstanding limitations. A roadmap PR does not complete a wave.

## Ownership

Fathom owns shared infrastructure. Station management extends fathom-stationd. Each app retains a standalone path.

- [FathomCW](https://github.com/fathomradio/fathomcw/blob/main/docs/ROADMAP.md) — CW decoding, skimming and keying.
- [FathomDigital](https://github.com/fathomradio/fathomdigital/blob/main/docs/roadmap.md) — Digital modes, messaging and exchange completion.
- [FathomModem](https://github.com/fathomradio/fathommodem/blob/main/docs/roadmap.md) — HF transport and host protocols.
- [FathomLogger](https://github.com/fathomradio/fathomlogger/blob/main/docs/roadmap.md) — Authoritative logs, clubs, awards and contest workflows.

## [Wave 4 · Adopt the shared foundation across all four apps](https://github.com/fathomradio/fathom/issues/10)

Own shared crates, station daemon and UI contracts. Publish a tested revision and compatibility table. The current pin and results are in [compatibility.md](compatibility.md).

- Pin and document the reviewed foundation revision and local overrides.
- Verify the merged Logger migration and finish the three remaining app migrations.
- Run all apps with the daemon present and absent. Preserve standalone logging, passive receive and existing modem ports. Record supported app and daemon versions.

Follow the [CW](https://github.com/fathomradio/fathomcw/issues/114), [Digital](https://github.com/fathomradio/fathomdigital/issues/5), [Modem](https://github.com/fathomradio/fathommodem/issues/22) and [Logger](https://github.com/fathomradio/fathomlogger/pull/8) migrations. Verify [private dependency access](https://github.com/fathomradio/fathom/issues/8) without embedding credentials.

## [Wave 5 · Validate station ownership, passive receive and Pi 5 performance](https://github.com/fathomradio/fathom/issues/7)

Maintain the simulator, hardware evidence and per-platform performance budgets.

- Build a repeatable fake station with recorded CAT replies, audio fixtures and disconnects. Test all four apps together.
- Publish a hardware matrix covering IC-7300 and panadapter, FT DX10, RTL-SDR V4 and Pi 5. Capture passive command traces, watchdog release, owner crash and reconnect results.
- Record CPU, memory and latency by workload and hardware. Agree regression budgets before release. Include automated cross-application regression tests in the suite test harness. Keep simulated, bench and on-air evidence separate.

Run passive tests with reporting disabled. Inspect command traces for zero PTT commands and no rigctl `t` queries. Test keying separately with fake loads. Record OS, driver, firmware, antenna path and software revisions. Include a power cut during a log commit.

## [Wave 6 · Unify station configuration, discovery and diagnostics](https://github.com/fathomradio/fathom/issues/11)

Own the control panel, device registry, clock health, pairing and versioned API.

- Build a station panel over fathom-stationd. Configure named rigs, audio, antenna and amplifier profiles once. Display owner, CAT, audio, clock offset, app versions, replication and backup health.
- Add opt-in discovery and authenticated pairing with expiring codes or QR, fingerprint checks and revocation. Keep existing endpoints loopback-only. Review the separate field transport before enabling it.
- Expose a versioned client API with compatibility checks and a sample read-only client. Test GPS time offline, stale telemetry, manual entry and redacted diagnostic export.

In one panel, select a rig and see audio routing, active clients, pending QSOs and last backup. Unplug CAT and verify that stale values stop filling entries. A support bundle must omit tokens, private logs and precise locations by default.

## [Wave 7 · Make multi-operator logging durable across computers](https://github.com/fathomradio/fathom/issues/12)

Provide authenticated transport and stable device identities. Leave log persistence with Logger.

- Implement personal and club roles, shifts, assistants, per-position radio pairing and source attribution. Preserve lossless ADIF and operator history.
- Commit the QSO and outgoing event locally together. Deliver removable-media exchange before authenticated live replication. Verify stored IDs and revisions, replay gaps and surface conflicts.
- Pass all Logger roadmap interruption tests, including restoring an old server with an empty outgoing queue. Two laptops must converge after duplicate replay and interrupted edits.

Run the [Logger field tests](https://github.com/fathomradio/fathomlogger/blob/main/docs/roadmap.md#required-fault-injection-tests) with two independent laptops. Display the operator, club call and logging assistant separately. A second machine must commit a revision before it counts as a replica. Reconcile actual records even when counts agree. Never mount the live SQLite file on a shared drive.

## [Wave 8 · Deliver POTA Field Mode and disaster recovery](https://github.com/fathomradio/fathom/issues/13)

Expose field readiness, GPS health and disconnected station status.

- Prepare offline maps, parks, roster, callsign and award data, station templates, recovery media and GPS checks before departure.
- Provide live totals, duplicate and band warnings, propagation and band conditions with source age, offline spotting queues with expiry, and per-device replication health.
- Run a disconnected activation and restore an encrypted backup on a spare laptop. Require device accounting, integrity checks, operator attribution and a validated club ADIF manifest before verified closeout.

Before departure, download maps and catalogs and test the spare machine. In the field, join by QR and show per-operator totals, park-to-park contacts and outstanding devices. At teardown, flag missing logs, validate club and operator calls, and show the backup location. Allow partial recovery exports even when verification fails.

## [Wave 9 · Coordinate voice, contests and multiple transmitters](https://github.com/fathomradio/fathom/issues/14)

Arbitrate transmit resources and route audio, antenna, amplifier and rotator requests.

- Provide operator voice profiles, recorded exchanges, footswitch and keyboard or Stream Deck control, monitoring and contest macros. Make recording and local transcription optional with consent and retention controls.
- Model independent radios, band occupancy, SO2R, shared antennas, amplifiers, rotators and hardware interlocks. Require explicit local authorization and fail closed on stale ownership.
- Use simulated loads to test conflicting requests, stuck input, app crash and lease expiry. Verify each independent transmit path and physical interlock before field use.

Include per-operator voice keying for SSB, audio routing, optional QSO-linked recordings and keyboard shortcuts. Keep physical interlocks in place. An operator must be able to stop playback locally. Associate optional recordings with the correct QSO and keep speech recognition local. Test simultaneous voice, CW and digital requests against a shared antenna.

## [Wave 10 · Ship remote access, mobile operation and unified releases](https://github.com/fathomradio/fathom/issues/15)

Own signed packages, remote access policy, plugin API and satellite tracking services.

- Start with a read-only mobile dashboard. Review remote permissions, revocation, audit, local override and loss-of-link behavior before permitting control. Keep remote transmit disabled by default.
- Ship selectable Windows, macOS and Linux installs and headless Pi packages. Include stable and testing channels, offline bundles, signed updates, compatibility checks and tested rollback.
- Publish a versioned plugin SDK and sample integration. Validate satellite tracking, rotor limits and Doppler correction against recorded passes. Run a disconnected upgrade and recovery drill.

Begin with read-only mobile status. Preserve local authority on loss of the remote link. Offer one installer with selectable station services and apps, shared configuration and a compatibility check before changes. Exercise a plugin against two API versions and restore a pre-upgrade log before approving rollback.

### Field networks and remote stations

**Field Network (Waves 7–8).** Pair laptops on a local Wi-Fi or Ethernet network at a park or contest. No internet, VPN or account service is required. Scope replication to the activation. A lost coordinator must leave local logging available. On reconnect, reconcile stored records before declaring the log verified. Joining the log confers no radio privileges.

**Remote Station (Wave 10).** The operator provides connectivity to the shack. Document NetBird and Tailscale as examples, alongside WireGuard, ZeroTier or an existing private routed network. Fathom does not configure the VPN or require a specific provider, public port forwarding, Fathom relay, subscription or cloud account. Support a saved private address or hostname without relying on broadcast discovery.

Both modes use the Wave 6 device registry, authenticated encrypted sessions and versioned application messages. Keep network access off by default. Only the optional gateway may listen on an explicitly selected private interface and address after design review. If that interface disappears, stop serving it and never fall back to a wildcard address. Keep stationd, raw CAT and PTT, rigctld, modem host ports and internal IPC local.

1. **Pair.** The local operator approves an expiring invitation, verifies the device fingerprint and grants a named user access to specific stations. Network membership alone grants nothing. Audit grants, commands and revocation. Reject revoked devices even after reconnect.
2. **Observe.** Start with a read-only browser and mobile dashboard. Show station health, latency, audio freshness and connection state. Authorize receive audio, spectrum and waterfall streams separately from log access.
3. **Control.** After review, add mediated tuning and low-latency bidirectional audio. Require separate permission for station control, microphone audio and transmit. Keep remote transmit disabled by default. The local station owner enforces exclusive leases, hardware interlocks, a watchdog and immediate local override.
4. **Recover.** On link loss, revoke remote control, release transmit locally and discard queued commands, keying and microphone buffers. Reauthenticate before restoring permitted status streams. Require a new grant to control and a fresh explicit action to transmit. Never replay a transmit request.

**Release checks.** Run a field activation without internet or VPN. Separately exercise two operator-managed network providers, an unauthorized peer, interface removal, a revoked device and simulated link loss while keyed into a dummy load. Verify local release without a remote acknowledgement, continued local logging and zero automatic retransmissions of control commands.
