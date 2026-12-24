# Roadmap

FathomLogger ([fathomradio/fathomlogger](https://github.com/fathomradio/fathomlogger)) is delivered as a logbook that works with the radio off and the network off, then grows contesting, awards, uploads, and the suite bus around that file. Each phase keeps the ADIF record lossless and keeps the UI thread off the database. Shared crates and `fathom-stationd` live in [fathomradio/fathom](https://github.com/fathomradio/fathom). DSP, modems, and decoders stay in [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw), [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem), and [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital).

The [desktop shell](shared-ui-spec.md) in `src-tauri/` and `web/` calls the logbook engine.

The [multi-operator roadmap](#multi-operator-pota-and-club-stations) starts with offline club logging and builds toward live multi-computer activations.

## Where things stand

On 2026-12-24.

- **To build:** nothing that can be built now.
- **Waits for data:** the status of QSL bureaus, for which no public list was found (L016).
- **Decided against for now:** a live SOTA feed, and roles in a shared club log.
- **Needs real accounts, programs or equipment:** [#144](https://github.com/fathomradio/fathomlogger/issues/144).

## FathomVoice and station history

Follow [the implementation issue](https://github.com/fathomradio/fathomlogger/issues/19), [FathomMap](https://github.com/fathomradio/fathom/issues/27) and the [suite integration plan](https://github.com/fathomradio/fathom/issues/26). They are built and tested with simulated radios.

1. **Make the log usable offline.** Deliver the keyboard-first desktop entry line and interactive frequency band map. Link FathomMap selections to a reviewable draft. Show dupe, contest multiplier, DXCC, worked grid and QSL confirmation state separately. Let the operator correct an entry before saving. Queue optional online updates with visible failures and retries.
2. **Build the activity timeline.** Search by callsign, UTC, band, station or activation. Connect observations, frequency changes, messages, files, equipment events and optional recording references to saved contacts. Deduplicate by source and event ID. A spot is evidence of reception only. Explain each suggestion with its source and age, including a needed state, grid, DXCC entity, multiplier, returning station, band opening or nearby activation. Allow per-rule muting and deletion of history without deleting contacts. **Built:** **Activity** searches contacts, kept spots, messages, where the radio stayed, equipment events, file transfers and recordings together, or one kind by itself, with deletion. **Worth a look** names band openings, near activations and returning stations with source and age, each kind with its own switch. Open: a run with a real station, and rows for messages that FathomDigital's own mail sends.
3. **Add FathomVoice inside Logger.** Start with SSB, AM and FM receive monitoring, local replay, per-operator microphone profiles, gain and clipping checks, EQ, optional recording and local transcription. Offer contest exchange suggestions for review. Keep audio, transcripts and microphone permissions out of shared logs by default. Use the shared audio service for processing. Built: receive monitoring, replay, recordings with contacts, microphone checks with gain and tone, messages per operator, and transcription by a program the operator chooses, with calls and numbers offered for review. Not tried with a real radio, microphone or speaker.
4. **Enable supervised voice operation.** Add recorded CQ and exchange buttons, keyboard shortcuts, transmit monitoring and opt-in VOX with explicit arming. Logger requests playback from the station owner. Only that owner can key the radio, enforce a watchdog and stop transmission. Disarm on operator, band or device changes. Never route received, previewed or replayed audio to the transmitter. Built: phone keys ask for the operator's own recording, and voice keying is armed by hand and kept armed by the window. `fathom-voice` in the foundation sends both under the station's lease. A talk key, for a foot pedal or a Stream Deck that types one, sends the microphone while it is held. The voice sender can play a message on the operator's headphones as it goes out. Tested with a simulated radio and sound cards only. A pedal that works while another window is in front, and a first test into a dummy load, are open.

**Acceptance.** Work an offline activation with GPS time, cached park and summit data and reduced display power. Log across a restart, restore a backup to a second machine, verify stored contacts, then reconnect and upload once. On a simulated station, change operators during a recorded CQ. Playback stops, the key releases and no old message resumes. Reject a conflicting CW request. With station services down, manual logging and local search still work.

## Suite milestones

Track the [logging and hunting acceptance checklist](operating-coverage.md) alongside these milestones. It expands the existing work into 69 independently reviewable requirements. [Suite tracking](https://github.com/fathomradio/fathom/issues/46) records cross-app results.

The [suite roadmap](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md) sets the integration order. Waves 4 and 6 are finished. Each wave links to its acceptance checklist.

Local phases describe product development. Suite waves describe integration across apps. Start identity work in Phase 1 and handoff in Phase 2. Use the [multi-operator acceptance tests](#multi-operator-pota-and-club-stations) for Waves 7 and 8.

| Wave | FathomLogger deliverable |
| --- | --- |
| [4 · Adopt the shared foundation across all four apps](https://github.com/fathomradio/fathom/issues/10) | Maintain shared ADIF, callsign, station IPC and theme integration. Check standalone startup with no daemon. |
| [5 · Validate station ownership, passive receive and Pi 5 performance](https://github.com/fathomradio/fathom/issues/7) | Verify passive station access, delayed imports, disk-full handling and backup restoration on a spare machine. |
| [6 · Unify station configuration, discovery and diagnostics](https://github.com/fathomradio/fathom/issues/11) | Show per-position rig, audio, clock and replication health. Keep manual logging available during outages. |
| [7 · Make multi-operator logging durable across computers](https://github.com/fathomradio/fathom/issues/12) | Deliver personal and club identities, operator handoffs, durable local saves, offline bundles and verified multi-computer sync. |
| [8 · Deliver POTA Field Mode and disaster recovery](https://github.com/fathomradio/fathom/issues/13) | Own the activation planner, shared dashboard, export review, backup recovery and end-of-day report. |
| [9 · Coordinate voice, contests and multiple transmitters](https://github.com/fathomradio/fathom/issues/14) | Own contest entry, voice profiles, recorded exchanges, band occupancy and SO2R coordination through the station owner. |
| [10 · Ship remote access, mobile operation and unified releases](https://github.com/fathomradio/fathom/issues/15) | Provide a scoped mobile log view, audit history and explicit permissions for remote edits. Verify recovery after version rollback. |

### Field and remote access

Follow the [suite gateway plan](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md#field-networks-and-remote-stations). Field events use a local network without internet or VPN. Remote operators supply their own private network, such as NetBird or Tailscale. Require explicit device and user permissions in both modes.

Keep field replication independent of remote station control. An activation invitation permits only assigned log operations. Offer mobile viewing first and require a separate grant for edits. Test that a VPN outage leaves local saves available, then verify persisted revisions after reconnect without replaying radio commands.

## Phase 0 — Engine scaffold

The engine provides the following foundations.

- Domain types: `Qso`, `StationProfile`, `AdifField`, contest session, POTA and SOTA classification.
- ADIF 3.1.x parse and write, Cabrillo 3.0 export, round-trip tests that keep application-defined and user-defined fields.
- SQLite WAL, FTS5, migrations, park and summit rows, persisted sync jobs.
- Award math for DXCC, WAS, VUCC, WAZ, IOTA, and POTA hunter versus activator.
- Spot de-duplication, needed-entity marks, and a QSY request.
- Sync queue with backoff, lease recovery, and conflicts.
- Suite bus, single radio owner, and a WSJT-X UDP codec for schema 2 and 3.
- Shared UI contract with FathomCW, FathomDigital, and FathomModem.

Not in this phase: a window, live sockets, or an upload to any service.

## Phase 1 — Offline log

The operator can keep a log with no network and no other suite app running.

- ADIF import and export from the command line and, later, the window, using the lossless field list already on `Qso`.
- A logbook file under the platform config directory, opened on the logbook thread.
- Station profiles, including the call, grid, power, antenna, and the POTA or SOTA reference for the session.
- An offline park and summit catalog the operator supplies. The `parks` and `summits` tables are the store. The app does not download a catalog until the operator asks.
- Entry validation: call, date, time, band against frequency, report, park list, summit reference.
- Search over call, comment, park, and grid through FTS5. Saved contacts support exact call, UTC day and minute, band, mode, station and operator filters. **Activity** covers contacts and what the timeline keeps.

Acceptance: a file of mixed standard, application-defined, and user-defined fields imports, searches, and exports with those fields intact.

## Phase 2 — Desktop shell

The window from [shared-ui-spec.md](shared-ui-spec.md).

- Tauri v2, React 19, TypeScript, Vite 8, Tailwind CSS v4, Radix UI, Lucide, oxlint.
- Default window 1280×820, resizable, size and position restored.
- IBM Plex Sans and IBM Plex Mono. The shared `@fathom/theme` themes, 30 of them, or the system's choice.
- Keyboard-first entry: call focused, Enter logs, the call field returns, dupe and multiplier state visible before the keystroke commits.
- The entry line sends commands to `spawn_logbook`. It does not open SQLite.

Acceptance: logging, search, and ADIF import and export work in the window with the network disabled, and the theme tokens match the spec.

Status: the window, the entry line, the dupe check, search, the key reference, settings, ADIF import and export, the station bus link (peer dots, the radio's dial, contacts from other apps, bus spots and the QSY keys) are built in `src-tauri/` and `web/`. Spots show what working them would add (new entity, state, grid, zone, island or park) from a `WorkedSet` built from the log and rebuilt after each new contact. Bus spots carry only a grid, so today the badge is "new grid" until spots carry more. The station profile is edited in the settings drawer by the same rules as `fathomlogger profile`.

Enter or a double click on a log row opens the contact to correct or delete it. A correction is checked by the entry line's rules and changes only the fields the form shows, so unknown and application-defined ADIF fields stay. Every edit, delete and restore is a numbered revision with the contact before and after (schema 007), and the form lists what changed. A deleted contact leaves the table, search, dupe check, awards and export, stays in the file, and comes back with the same ID from Ctrl+Z or the settings drawer. The Correct dialog applies one correction (band, mode, station call, operator, own park or summit, or a clock offset in minutes) to the contacts the log or a search shows, all or none, each as a revision. It also lists contacts with the same call, band and mode within a chosen number of minutes for review; it never merges them. A corrected contact is queued again for every upload target that is switched on (see Phase 5).

The QSL dialog queues paper cards for the contacts the log or a search shows, by bureau, direct, manager or electronic route. It groups the waiting contacts into one card per station and route, prints them as labels three across or one card per page, and marks them sent with today's date only after the operator confirms the print. Received cards are recorded by call and UTC date range and count under the paper card source on the award dashboard. The state lives in `QSL_SENT`, `QSL_SENT_VIA`, `QSLSDATE`, `QSL_RCVD`, `QSL_RCVD_VIA` and `QSLRDATE`, and each change is a revision. The award dashboard also counts slots a sponsor granted, read from `CREDIT_GRANTED` with the ADIF credit names for each award, band and mode (`DXCC`, `DXCC_BAND`, `WAS_MODE`, `CQWAZ_MIXED`, `VUCC_BAND`, `VUCC_SAT`, `IOTA` and the rest); importing the sponsor's ADIF report fills the field on contacts already in the log.

## Phase 3 — Activities

Workflows on top of the same QSO.

- POTA activator, hunter, park-to-park, and two-fer / N-fer, with the offline park list resolving a reference to a name.
- SOTA activator, chaser, and summit-to-summit.
- Contest sessions: keyboard entry, dupe by call plus band plus mode, live points and multipliers, Cabrillo export of the session.
- Award dashboards for DXCC, WAS, VUCC, WAZ, IOTA, and POTA, including worked versus confirmed.

Acceptance: a contest fixture and a POTA activation fixture produce the score and the park credits the engine tests already describe, shown in the window.

Status: the window's Awards dialog shows worked and confirmed counts for DXCC, WAS, WAZ, grids, IOTA and POTA from the whole log. The operator picks which confirmations count (paper card, LoTW, eQSL; card and LoTW by default), read from `QSL_RCVD`, `LOTW_QSL_RCVD` and `EQSL_QSL_RCVD`. The dialog also counts every award per band and per mode group (CW, phone, digital), and VUCC band by band from 6 m up with satellite contacts (`PROP_MODE` `SAT`) apart, taking every square of a `VUCC_GRIDS` grid-line contact. Every Phase 3 item is now in the window. While a call is typed, the window lists matching calls from the log and an optional operator-supplied `MASTER.SCP` file (the format FathomCW reads), the calls one character away, and what the station sent last time from the log or an optional call history file. With an operator-supplied `cty.csv`, it also shows the entity and zones of the call and marks new ones, spots get new-entity and new-zone marks, and awards count contacts whose record has no entity or zone. The Awards dialog has a five-year CQ DX Marathon table, and lists each DXCC entity, state and CQ zone as needed, worked or confirmed, band by band. A saved contact never changes. Alt+E puts the suggested exchange in the received field; nothing changes the line by itself. Beside the score the window shows contacts in the last 10 and 60 minutes and band changes, plus on time and breaks when the setup names the contest's shortest off period. The Contest dialog adds a table of contacts per UTC hour. A Cabrillo log imports back into the log from the settings drawer, or into ADIF with `fathomlogger from-cabrillo`; a re-import adds nothing twice, `X-QSO` lines stay out, and `DG` lines need the operator to name the digital mode. The Contest dialog loads a [contest definition](contest-definitions.md) file with points by mode group, several multipliers counted once or per band or mode, a dupe rule per band and mode, per band or per contest, rover locations, county and grid lines that count for each side, and band-change limits per operator category, which the entry line warns about before a contact would break one. F1 to F8 send function-key messages: a CW set whose templates fill `{MYCALL}`, `{CALL}`, `{RST}` and `{EXCH}` from the entry line (cut numbers optional), and a voice set that names recordings, edited in the settings drawer. Each key is a station API 1.7 `message_request` on the bus, and Esc sends `message_stop`; the logger never keys the radio, and nothing is sent without a station that relays messages. The desktop cluster client handles spot posting from the entry line under [#44](https://github.com/fathomradio/fathomlogger/issues/44).

The Contest dialog starts a session by `CONTEST_ID`, points per contact, a multiplier (none, DXCC entity, US state or grid square) and a first UTC day. While it runs, the entry line marks a contest dupe (same call, band and mode anywhere in the session) and says what the contact would add before Enter, the window shows the live score, new contacts carry the `CONTEST_ID`, and the session exports as Cabrillo with the claimed score. State and grid multipliers are read from the received exchange when the record has none. DXCC multipliers use the entity in the record, or the one the operator's country file gives for the call.

## Phase 4 — Spots

Listeners, still off until enabled, feeding `Aggregator`.

- Telnet DX cluster.
- RBN.
- POTA activity API. The SOTA feed is left out, because its terms do not allow it (2026-12-24).
- PSK Reporter.
- De-duplication across sources, needed-entity highlighting from `AwardTracker::worked_set`, and one-click QSY through the rig hub rather than a second COM port.

Acceptance: two sources spotting the same call inside the window collapse to one row, a worked entity is not marked needed, and QSY is a bus event.

Status: the desktop accepts a callsign-only DX cluster feed alongside suite spots. It merges matching reports, filters by band and mode, and sends public spots after review. The band map draws one band's spots to scale with the radio's dial. Parks and summits named in a spot's comment show whether they were worked before or today, and follow the activator ([#81](https://github.com/fathomradio/fathomlogger/issues/81)). Verify interoperability with live clusters separately. A selected spot can fill an empty draft without a tuning request. The draft keeps its frequency and mode through retunes until released, saved or cleared. FathomMap displays current contact results and filtered spots offline, with confirmation sources from Awards. Map selection can open a saved contact or start a draft on request. A two-app test with live CW and reconnect remains open. Dedicated RBN, POTA, SOTA and PSK Reporter clients remain open.

The map and the spot list can be shown on a TV, a tablet or a second monitor in its web browser, off by default. Each screen is accepted by the operator and shows the map, the list, both or nothing. Open: real TVs, casting and video streams.

## Phase 5 — Sync

The queue in `fathomlogger-sync` gains real transports. Each target has its own switch and defaults to off.

- Completed contacts to other logging programs on the operator's network by datagram. This app is the only sender in the suite, so a contact cannot go out twice.
- LoTW through TQSL and ADIF.
- QRZ Logbook.
- ClubLog.
- eQSL.
- HRDLOG.net.
- POTA uploads.
- Callsign lookup with a local cache so a later lookup works offline.

Retries, the lease, and conflicts stay in the queue. A conflict is shown to the operator. The logger does not overwrite either side on its own.

Acceptance: with the network disabled, a logged QSO sits in `sync_jobs` until the target is enabled. A forced conflict stays in `conflict` and is absent from `due`.

Status: the settings drawer's Sync section has one switch per upload target (LoTW, QRZ Logbook, Club Log, eQSL, HRDLOG.net, POTA), all off by default and kept in the logbook file (schema 008). While a target is on, every contact saved from the entry line, an import or the station bus is queued for it as an ADIF record. POTA takes park activations only. A correction or bulk correction updates a waiting job, or queues the contact again once it was sent. Delete withdraws a waiting job and restore queues it again. Changes to confirmation and upload-status fields send nothing. **Queue earlier** adds the contacts from before the switch, once. Each target shows waiting, sent, failed and conflict counts and the last error, and **Retry failed** starts failed jobs again from the first attempt. Off keeps the queue. **Send now** sends the LoTW queue by TQSL, for one station call and location at a time. QRZ Logbook, Club Log, eQSL and HRDLOG.net are sent to directly, with the operator's own key for each. Each can also send by itself, off by default, and the waiting contacts can be listed and exported. POTA has no transport yet; it is next. Callsign lookup asks QRZ, HamQTH and Callook in the operator's order, keeps the answers beside the logbook and uses the log last.

## Phase 6 — Suite hub

FathomLogger, FathomCW, FathomDigital, and FathomModem on one machine.

- WebSocket bus on `127.0.0.1` carrying `SuiteEvent`.
- One owner of the radio. The others display frequency and mode and send QSY requests.
- Automatic QSO ingestion from FathomDigital, FathomModem, and from WSJT-X Logged ADIF / QSO Logged datagrams.
- A WSJT-X UDP listener that ignores message types it does not know.

Acceptance: a decoded WSJT-X Logged ADIF datagram becomes a QSO in the log, and a second suite app cannot claim the COM port while the first still owns it.

## Multi-operator POTA and club stations

**Built, except for the club roles.** What is left is a test with two real laptops ([#144](https://github.com/fathomradio/fathomlogger/issues/144)). Two operators should be able to arrive at a park with two laptops and two radios, trade seats, lose connectivity and leave with one reviewed club log. A solo operator can still open a local file and log immediately. No account service, club or network is required for solo use.

Build the identity model in Phase 1 and the handoff in Phase 2. Deliver a complete offline club export before building live collaboration. Phase 5 handles external uploads. Phase 6 supplies local radio state. Phase 7 connects computers.

### Phase 1 — People, clubs and activations

Keep each person signed in as themselves. One person can belong to several clubs. The club owns its logbook and assigns roles to members. Joining a club never shares a personal log, credentials or upload settings.

Decided on 2026-12-24: a shared log has no roles for now. Everyone who joined can correct any contact, and all versions are kept.

| Record | What it answers |
| --- | --- |
| Person and callsign history | Who was at the microphone or key? Which call did they use that day? |
| Club and membership | Which club can this person act for, in which role and for what dates? |
| Activation | Which logbook, on-air call, UTC dates, location, grid and park references apply? |
| Station and shift | Which radio position, computer, operator and optional logging assistant were active at this time? |
| Contact and revision | Who made the contact, who entered or amended it, and what was the original exchange? |

Use stable IDs independent of callsigns and device names. Snapshot the station call, operator call, location and park references on each QSO. Changing a roster, profile or shift must never rewrite past contacts. Keep imported fields intact. Migrate existing files into a personal logbook without guessing missing operators.

Roles are not built. The plan for them was:

- Officers invite or remove members and assign activation leads. Leads prepare a field roster, approve corrections and manage the club export.
- Assigned operators log and correct their own contacts. A designated assistant can enter contacts for a named operator. Record the assistant separately in the audit history. A viewer has read access only.
- Cache the authorized roster before departure. Scope offline access to the activation and its expiry. On reconnect, quarantine writes with disputed permissions for lead review. Preserve the original entries.

### Phase 2 — Run a shift on one computer

1. Choose **Personal** or a club, then start or resume an activation. Reuse a saved station layout but confirm today's park, state, grid and on-air call.
2. Pick a radio position and operator. Keep club call, operator, park, radio, band, mode and sync state visible beside the entry field. Personal and club drafts stay separate.
3. Choose **Change operator** from the keyboard. Finish, park or discard a pending entry before switching. A parked draft retains the original operator. Keep the radio and park selected and return focus to callsign entry.
4. Show totals by operator, station and activation. Give members a filtered view of their club contacts without silently copying QSOs into personal upload queues.

**Started.** The window covers one shared computer. Ctrl+O or **Op** changes the operator and keeps the station call, park and radio. A half-typed contact is parked, or discarded when asked. A parked contact stays through a restart, keeps its frequency and is credited to the operator who started it, whoever finishes it. The change asks the station to stop a message still being sent. The dialog counts contacts by operator under the current station call, for the UTC day and in all. The same dialog names the radio position and who types for the operator. Each contact keeps the position (`APP_FATHOMLOGGER_POSITION`) and, when that is not who made it, who typed it (`APP_FATHOMLOGGER_ENTERED_BY`) or corrected it (`APP_FATHOMLOGGER_CORRECTED_BY`). These fields go into ADIF exports and the shared log, and never to a log service. A new operator, position or typist begins a shift, and the last 20 are listed. A contact from another program is credited to the shift it began in, even when it arrives later, unless that program names an operator itself. `position:R01` finds a position's contacts. Clubs and their roles remain open.

**First field test.** K1ABC logs under N0CALL at US-9998. W1AMXY takes over with a draft pending. A helper completes the original draft. Reopen the file offline and confirm the first contact credits K1ABC, the next credits W1AMXY and the edit history identifies the helper. Switching back to personal logging must clear the club defaults.

### Phase 5 — Review and submit one club log

Provide offline ADIF export as soon as Phase 1 records are available. Add network submission only when the target supports it and a lead enables it.

- For club QSOs write the club call to `STATION_CALLSIGN`, the actual operator to `OPERATOR` and the worked station to `CALL`. Keep station labels such as R01 out of those fields. Preserve precise modes, UTC, band, own park references and separate park-to-park fields.
- Preview by club, park and state. Flag missing identity, self-contacts, ambiguous imports, overlapping shifts and likely duplicates. Compare UTC, worked call, band and mode across stations. Keep both observations until reviewed. Never discard a contact solely because another station worked that call.
- Show outstanding device logs and unresolved revisions. Require a lead to resolve conflicts and account for missing devices before finalizing. Save a dated export manifest with QSO IDs, revisions, target and receipt or manual submission status. A retry must not submit the same batch twice. Flag uncertain delivery for verification.
- Keep personal and club destinations separate. POTA allocates operator credit from accepted club contacts. Do not automatically submit the same contacts again as personal QSOs.

### Phase 6 — Pair each station with its radio

Run the bridge on the computer attached to the radio. Reuse the local suite owner and `StationLink`. Give each position a stable identity, a friendly label and a test showing the last frequency, mode, source and update time. Remember the pairing across restarts and operator changes.

Start receive-only. Show stale data after missed updates, stop filling new entries from stale values and allow manual entry. Never change a draft silently after reconnect. Route explicit local tuning requests through the owner. No PTT, rig polling by remote clients or second CAT connection. Bind WSJT-X and suite imports to a position and shift at contact time. Hold ambiguous or delayed imports for review.

**Acceptance.** Feed two mock radios different bands. Disconnect one, switch operators and replay a delayed digital QSO. The other position stays live, the old QSO retains its operator and no passive client sends transmit commands.

### Phase 7 — Multiple computers at the park

**7A. Disconnected first.** A lead prepares an activation package with its ID, roster, stations and assignments. Each laptop keeps its own SQLite file behind `spawn_logbook`. Exchange authenticated change bundles by removable media. Never open a shared SQLite file over a network drive. Importing the same bundle twice must produce identical totals.

**7B. Live field network.** The operator chooses between a coordinator on a designated laptop and laptops that exchange directly with each other. Both use the same IDs, revisions and conflict review. Build the coordinator first. Pair devices with a short-lived invitation and verify the coordinator fingerprint. Use an authenticated encrypted transport scoped to one activation. Keep Logger, CAT and suite listeners on loopback. The field transport is separate and explicitly enabled. It follows the [reviewed suite design](https://github.com/fathomradio/fathom/blob/main/docs/gateway-design.md). No internet dependency or automatic discovery on public networks.

**Built so far: the coordinator.** One computer listens at one private address the operator names. The others join with a one-time code after comparing its fingerprint, and the coordinator's operator accepts each one. The two sides compare digests of every stored contact and its versions, send what differs, and count a contact as copied only after the other side committed it. The window lists each computer, how far behind it is and when it was heard from, and says when all of them hold the same. The interruption table and the release test below run against real log files and TLS connections on one computer, with a coordinator process that ends itself before and after its commit. **Export the final log** writes the shared contacts only while every computer is here and holds the same, with no conflict left; a computer that is gone for good is removed first. Beside the file goes a dated list with each contact's ID and version, the computers that were checked and the file's SHA-256. Still open: the test with two laptops on a real network and assigned roles.

**Built so far: every laptop with every other.** Each listens and calls all the others, with the same comparison, receipts and conflict review as the coordinator. A laptop joins any one of them with a code, and that operator's yes or no counts for all. Each signs its own entry in the list of laptops, and each two share a key of their own. Three laptops with real log files pass the test: any one off, one at a new address, contacts that arrive through a third, three versions of one contact, removal, return and leaving. Every operator who joined may correct any contact, and all versions are kept.

**Built so far: a folder.** The window exchanges through a shared folder every 30 seconds, without a network listener. Each computer keeps one encrypted file there. The **Shared log** button counts contacts that no other computer has shown to hold. See [field-sync.md](field-sync.md).

Commit each QSO and its outgoing change atomically. Use unique event IDs, base revisions and durable acknowledgements. Compare stored content instead of counting sequence numbers, so a gap cannot go unnoticed. Send missing contacts after reconnect. Deduplicate retransmissions by ID. Keep competing edits and deletions for review. Never use laptop clock order to choose a winner. Show last contact, pending count and stale totals for each device.

#### A saved contact must survive a broken connection

The local database is the first destination for every entry, including live digital imports. The coordinator distributes copies. It is never required to save a contact.

| Operator sees | Required evidence |
| --- | --- |
| Saving | Keep the entry and its stable ID on screen. If storage is full or the transaction fails, retain the draft and show a retry action. |
| Saved locally | SQLite committed the contact, revision and outgoing event together with durable writes enabled. Only now clear the entry field. Show how many contacts still have just one copy. |
| Replicated | Another computer committed the contact and receipt together, then acknowledged the exact ID and revision. A socket write, heartbeat or queued message is insufficient. |
| Verified | Every participating device has reconciled the activation through the displayed checkpoint. Show the time and devices covered. Mark verification stale when a device drops out. |

On startup, periodically, on reconnect and before final export, compare the actual stored contact IDs and revision hashes, including deletion records. Check per-device sequence gaps and compare manifests even when counts and last sequence numbers agree. A checkpoint advances only through contiguous committed events. If a previously acknowledged contact is missing after a restore, rebuild it from a surviving replica or retained history. Keep the source record after acknowledging it. Never infer a deletion from an absent row.

Expose **Verify log** on every laptop. List each missing or divergent QSO by UTC, call and originating station. Offer replay, conflict review and a recovery bundle without requiring SQL or database replacement. Recheck the destination after repair. Block a verified final export while any device is unaccounted for or any gap remains. Allow a clearly marked partial backup at any time.

A single offline copy cannot survive destruction of its only disk. Warn the lead when a station has unreplicated QSOs and offer a second encrypted copy on removable storage before teardown.

#### Required fault-injection tests

Kill the coordinator or cut the link at each point below. Restart both computers, reconnect and inspect the persisted QSO rows after a second restart. A green connection indicator alone cannot pass a test.

| Interruption | Expected result |
| --- | --- |
| Local disk full before commit | No success indication. Retry the same draft once storage is available. |
| Local commit succeeds, app exits before sending | The contact and its pending event survive restart. The receiver stores exactly one QSO. |
| Coordinator receives the message, then dies before commit | The origin retries without waiting for another contact to trigger sync. |
| Coordinator commits, then loses its acknowledgement | Replay returns the original receipt without inserting a duplicate. |
| Event 42 arrives before 41, then the link drops again | Detect the hole, fetch 41 and verify both records before advancing the checkpoint. |
| Restore an older server backup after the origin cleared its pending queue | Find the missing QSO by comparing stored records, repair it and verify its revision on disk. |
| Two logs contain equal totals but different contacts | Recover both missing contacts. Keep conflicting edits visible and preserve confirmed deletions. |

**Release test.** Two laptops log 25 distinct contacts each while disconnected. Restart one, reconnect in reverse order and replay both bundles twice. Both show 50 contacts. Edit the same contact on both computers and verify one visible conflict with both versions. Resolve it, disconnect the coordinator and continue logging. Restore the coordinator, compare the final logs and round-trip the club ADIF with correct operator and park attribution.

### Design references

- [N1MM network status](https://n1mmwp.hamdocs.com/manual-windows/network-status-window/) describes disconnected logging and the distinction between synchronizing new contacts and existing edits. [N3FJP networking](https://n3fjp.com/help/networkinghelp.html) discusses multi-PC operation under field conditions. Keep a shared live log and visible station status. Verify both new contacts and later edits after every interruption.

- [Wavelog club stations](https://docs.wavelog.org/admin-guide/administration/clubstations/) document club membership, account switching and member permissions. Keep the membership model and make the active shift explicit so operators can hand over without changing accounts.
- [WaveLogGate](https://github.com/wavelog/WaveLogGate) demonstrates a named radio bridge and digital logging inputs. Reuse the suite owner and expose connection health at the entry field. Implement from published interfaces under the repository's clean-room rules.
- [POTA club activation guide](https://docs.pota.app/docs/activator_reference/activator_guide_clubs.html) governs club attribution, spotting and log submission. Recheck the current guide before shipping an exporter.

## Cross-suite rule

A better interaction, token, or shortcut found in any of the four apps is adopted by the other three. The change updates [shared-ui-spec.md](shared-ui-spec.md) in the same pull request and names the follow-up for [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw), [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital), and [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem). Themes stay System, Deep (`data-theme="deep"`), Night, and Daylight. The logger dev server stays `127.0.0.1:43120`.
