# Roadmap

FathomLogger ([fathomradio/fathomlogger](https://github.com/fathomradio/fathomlogger)) is delivered as a logbook that works with the radio off and the network off, then grows contesting, awards, uploads, and the suite bus around that file. Each phase keeps the ADIF record lossless and keeps the UI thread off the database. Shared crates and `fathom-stationd` live in [fathomradio/fathom](https://github.com/fathomradio/fathom). DSP, modems, and decoders stay in [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw), [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem), and [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital).

The desktop shell is specified in [shared-ui-spec.md](shared-ui-spec.md) and is not in the tree yet. The engine in this repository is what that shell will call.

## Phase 0 — Engine scaffold

This is the current tree.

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
- Search over call, comment, park, and grid through FTS5.

Acceptance: a file of mixed standard, application-defined, and user-defined fields imports, searches, and exports with those fields intact.

## Phase 2 — Desktop shell

The window from [shared-ui-spec.md](shared-ui-spec.md).

- Tauri v2, React 19, TypeScript, Vite 8, Tailwind CSS v4, Radix UI, Lucide, oxlint.
- Default window 1280×820, resizable, size and position restored.
- IBM Plex Sans and IBM Plex Mono. Themes System, Deep, Night, and Daylight, with the tokens copied from FathomCW.
- Keyboard-first entry: call focused, Enter logs, the call field returns, dupe and multiplier state visible before the keystroke commits.
- The entry line sends commands to `spawn_logbook`. It does not open SQLite.

Acceptance: logging, search, and ADIF import and export work in the window with the network disabled, and the theme tokens match the spec.

## Phase 3 — Activities

Workflows on top of the same QSO.

- POTA activator, hunter, park-to-park, and two-fer / N-fer, with the offline park list resolving a reference to a name.
- SOTA activator, chaser, and summit-to-summit.
- Contest sessions: keyboard entry, dupe by call plus band plus mode, live points and multipliers, Cabrillo export of the session.
- Award dashboards for DXCC, WAS, VUCC, WAZ, IOTA, and POTA, including worked versus confirmed.

Acceptance: a contest fixture and a POTA activation fixture produce the score and the park credits the engine tests already describe, shown in the window.

## Phase 4 — Spots

Listeners, still off until enabled, feeding `Aggregator`.

- Telnet DX cluster.
- RBN.
- POTA and SOTA activity APIs.
- PSK Reporter.
- De-duplication across sources, needed-entity highlighting from `AwardTracker::worked_set`, and one-click QSY through the rig hub rather than a second COM port.

Acceptance: two sources spotting the same call inside the window collapse to one row, a worked entity is not marked needed, and QSY is a bus event.

## Phase 5 — Sync

The queue in `fathomlogger-sync` gains real transports. Each target has its own switch and defaults to off.

- LoTW through TQSL and ADIF.
- QRZ Logbook.
- ClubLog.
- eQSL.
- POTA uploads.
- Callsign lookup with a local cache so a later lookup works offline.

Retries, the lease, and conflicts stay in the queue. A conflict is shown to the operator. The logger does not overwrite either side on its own.

Acceptance: with the network disabled, a logged QSO sits in `sync_jobs` until the target is enabled. A forced conflict stays in `conflict` and is absent from `due`.

## Phase 6 — Suite hub

FathomLogger, FathomCW, FathomDigital, and FathomModem on one machine.

- WebSocket bus on `127.0.0.1` carrying `SuiteEvent`.
- One owner of the radio. The others display frequency and mode and send QSY requests.
- Automatic QSO ingestion from FathomDigital, FathomModem, and from WSJT-X Logged ADIF / QSO Logged datagrams.
- A WSJT-X UDP listener that ignores message types it does not know.

Acceptance: a decoded WSJT-X Logged ADIF datagram becomes a QSO in the log, and a second suite app cannot claim the COM port while the first still owns it.

## Cross-suite rule

A better interaction, token, or shortcut found in any of the four apps is adopted by the other three. The change updates [shared-ui-spec.md](shared-ui-spec.md) in the same pull request and names the follow-up for [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw), [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital), and [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem). Themes stay System, Deep (`data-theme="deep"`), Night, and Daylight. The logger dev server stays `127.0.0.1:43120`.
