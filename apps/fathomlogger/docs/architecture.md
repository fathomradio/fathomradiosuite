# Architecture

FathomLogger keeps the operator's log on disk and treats the network as an optional follower of that file. The desktop shell, when it exists, is a client of a logbook thread. It never opens SQLite itself, never blocks on a sync attempt, and never opens a COM port that another Fathom app already owns.

Use the [suite map](https://github.com/fathomradio/fathom#suite) to find the owning application for DSP, modems and decoders. Logger follows the [shared UI contract](shared-ui-spec.md) and exchanges rig state through `fathomlogger-ipc`.

## Crate graph

Direct dependencies on other Fathom crates, excluding development dependencies. See the [workspace manifest](../Cargo.toml) for shared revisions.

```mermaid
flowchart TD
  shared_adif["fathom-adif"]
  shared_callsign["fathom-callsign"]
  shared_ipc["fathom-ipc"]
  adif["fathomlogger-adif"]
  awards["fathomlogger-awards"]
  cli["fathomlogger-cli"]
  core["fathomlogger-core"]
  db["fathomlogger-db"]
  ipc["fathomlogger-ipc"]
  live["fathomlogger-live"]
  pairing["fathom-pairing"]
  spots["fathomlogger-spots"]
  sync["fathomlogger-sync"]

  adif --> shared_adif
  adif --> core
  awards --> core
  cli --> adif
  cli --> core
  cli --> db
  cli --> ipc
  cli --> spots
  core --> shared_callsign
  db --> core
  db --> sync
  ipc --> shared_ipc
  ipc --> core
  ipc --> adif
  live --> pairing
  live --> core
  spots --> core
  sync --> core
  sqlite[(SQLite WAL file)]
  db --> sqlite
```

The engine has no UI dependency. SQLite access stays in `fathomlogger-db`. The shared `fathom-ipc` crate provides the WSJT-X codec through [fathomlogger-ipc](../crates/fathomlogger-ipc/src/lib.rs).

| Crate | Owns |
| --- | --- |
| `fathomlogger-core` | `Qso`, `StationProfile`, `AdifField`, band, mode, grid, call, POTA and SOTA classification, contest session, `LogbookStore`, `MemoryLogbook`, `spawn_logbook`, `WorkedSet` |
| `fathomlogger-adif` | ADIF parse and write, `Qso::from_fields` via the core, Cabrillo 3.0, EDI |
| `fathomlogger-db` | WAL connection, migrations, FTS5, parks, summits, `sync_jobs` |
| `fathomlogger-awards` | DXCC, WAS, VUCC, WAZ, IOTA, POTA hunter and activator |
| `fathomlogger-spots` | Spot de-duplication, needed-entity marks, `QsyRequest` |
| `fathomlogger-sync` | Queue, backoff, lease, conflict hold |
| `fathomlogger-live` | Club log exchange over a private network, through a coordinator or between every two computers. Reads and writes the log through a trait, and has no radio, station or IPC dependency |
| `fathomlogger-ipc` | `SuiteEvent`, `RigHub`, `Bus`, station connection, WSJT-X schema 2 and 3 |
| `fathomlogger-cli` | `profile`, `parks`, `summits`, `import`, `search`, `export`, `check-adif`, `cabrillo`, `validate`, `station`, `listen`, `review`, `field`, `telnet` |

## Threads

The UI thread, the logbook thread, and the later network workers do not share a SQLite connection.

```mermaid
flowchart LR
  ui[UI thread]
  log[Logbook thread]
  spot[Spot thread]
  syncw[Sync worker]
  bus[Suite bus]
  ui -->|commands| log
  log -->|rows| ui
  spot -->|spots and QSY| ui
  spot -->|needed set| awards[AwardTracker snapshot]
  syncw -->|due jobs| queue[SyncQueue]
  log -->|enqueue| queue
  bus -->|rig state| ui
  bus -->|QSO ingest| log
```

`spawn_logbook` is the pattern the shell will use. It moves a `LogbookStore` onto a thread and answers `insert`, `get`, and `search` on a channel. Dropping the handle sends shutdown and joins the thread. A test covers that the caller never touches the store.

The spot aggregator and the sync queue are plain values. Phase 4 and Phase 5 put each on its own thread. They are not started in the scaffold, and they do not take the logbook connection. The sync worker reads and writes `sync_jobs` by sending those commands to the logbook thread, the same as any other write.

FTS5 maintenance is synchronous with the insert, inside the logbook thread, via SQL triggers. A keystroke waits for one row and its index update on that thread, not on the UI thread. A full `rebuild` of the FTS table, if one is ever required, also runs there.

## Domain model

A `Qso` is the contact the logger queries: call, station call, operator, UTC date and time, band, mode, frequency in hertz, reports, grid, DXCC entity, state, CQ and ITU zones, IOTA, SIG and MY_SIG, comment, contest exchange, and the original ADIF fields in order.

`Qso::validate` rejects a frequency outside the selected band, a malformed report, an out-of-range entity or zone, a bad IOTA reference, a bad state token, and a POTA or SOTA reference that does not match the shape. Band ranges are the union of the usual regional allocations so a QSO that was legal somewhere else still imports. They are not a license to transmit.

`Callsign` is uppercase and allows a portable designator (`K1AMXT/P`). `Grid` is a 4- or 6-character Maidenhead locator. `UtcDate` and `UtcTime` speak ADIF (`YYYYMMDD`, `HHMM` or `HHMMSS`). Frequency conversion is decimal, so `14.025` and `14.02500` are both `14_025_000` hertz.

`StationProfile` is the operator's side of the contact: call, operator, grid, entity, power, antenna, rig, and the default MY_SIG. One profile is the default.

### Activities

`Qso::activity` reads SIG and MY_SIG.

| SIG / MY_SIG | Result |
| --- | --- |
| MY_SIG `POTA` only | Activator. `MY_SIG_INFO` is a comma-separated park list. More than one park is a two-fer or N-fer. |
| SIG `POTA` only | Hunter. |
| Both | Park-to-park. |
| MY_SIG `SOTA` only | Activator, one summit reference. |
| SIG `SOTA` only | Chaser. |
| Both | Summit-to-summit. |
| `CONTEST_ID` set | The contest id is set alongside any of the above. |

A general DX contact is the case where all three are empty.

## Lossless ADIF

ADIF 3.1.x is the interchange format. `fathomlogger-adif` delegates parsing to the shared `fathom-adif` codec, which counts bytes. The length after the field name is a byte count, which is what the specification says for both ASCII fields and `I` (IntlString) fields. A test round-trips `café` as a 5-byte `I` value.

`<EOH>` ends the header. `<EOR>` ends a record. Text between fields, including a leading comment, is ignored. Field names are stored uppercase. The type indicator (`D`, `T`, `N`, `S`, `I`, `M`, `E`, `L`, `B`, or whatever the file wrote) is kept.

Two representations sit on the QSO:

1. Columns, for queries and validation.
2. `adif_fields`, the original ordered list, including `APP_*` fields and any user-defined name that is not in the standard set.

`Qso::to_fields` writes that list back. A field whose value did not change keeps its original text and its original type indicator, so `FREQ` `14.02500` and `TIME_ON` `1944` survive a round trip. A value the operator edited is rewritten. A known field the operator cleared is dropped. A known field they set that was not in the file is appended. Unknown names stay in their original order.

The database stores `adif_fields` as `adif_json` on the row. Export reads it back. The column values are a cache of the same record, not a second source of truth for fields the cache does not understand.

Cabrillo 3.0 is a contest projection, not a lossless log. `write_cabrillo` returns an error for an empty log or a contact missing a recognized mode, frequency or band, or a part of the exchange the contest's definition asks for. Otherwise it emits the header and one `QSO:` line per contact, in time order. A contact on a band or in a mode the contest does not have becomes an `X-QSO:` line. Mode becomes `CW`, `PH`, `FM`, `RY`, or `DG`, and only `CW`, `PH` or `DG` where the contest has three mode groups. Frequency is kilohertz on HF and the band (`50`, `144`, `432`) above it. The exchange columns are the reports, where the contest has them, then the exchange sent and received.

ADIF keeps an exchange that is a number alone in `STX` and `SRX`, and any other in `STX_STRING` and `SRX_STRING`. The logbook holds each side as one text. A file with both fields reads as the words, with the number in front where the words leave it out. Logs from before this split kept words in `STX` and `SRX`, and still read.

EDI (`REG1TEST;1`) is the log file of VHF contests in IARU Region 1, as section 15.3 of its VHF Handbook 11.01 describes it. `write_edi` writes one band: the header, the claimed score of that band alone, and one record for each contact in time order. A repeat has a `D` and no points, and a contact that does not count has no points. The points include the factor of a millimetre band. The file has only the characters from space to `~`, and `write_edi` returns an error that names any other. With several bands the desk writes a file for each beside the name the operator picked, and replaces another file there only when it is an EDI file.

## SQLite

`SqliteLogbook::open` sets, in order:

- `busy_timeout` of 5 seconds
- `foreign_keys = ON`
- `journal_mode = WAL`
- `synchronous = FULL`

WAL is set outside a transaction. FULL asks SQLite to sync the WAL on
each commit. This can slow bulk imports. Power-loss durability still
depends on storage honoring the flush. The process-exit test reopens
a real file without a clean close. It does not simulate hardware failure.

Version 2 adds a local creation journal. An insert trigger assigns each
contact a random 128-bit event ID, local sequence and initial revision.
The contact, full-text index and creation record commit together. The
migration assigns IDs to older contacts once, in local row order. Before
distributing copies of a legacy log, migrate the authoritative copy once.
Independently migrated copies will have different IDs.

A creation record identifies a local row. It is neither a replica nor
permission to share the row. Sync destinations remain off by default.
Version 9 below adds the rules for exchanging edits and deletions.
Acknowledgements and activation membership still need their own.

Version 7 records local edits. A correction, delete or restore raises
the creation record's revision by one and stores a `qso_revisions` row
with the contact before and after as JSON, in the same transaction. A
delete sets `qsos.deleted_at_ms` and keeps the row, so reads, search,
awards and export skip it while the fingerprint still blocks a replayed
import. Restore clears the mark.

Version 8 adds `sync_targets`: one row per upload target the operator
switched on, with when. A target with no row is off. It also indexes
`sync_jobs` by target and contact.

Version 9 adds `field_versions` and `field_heads` for contacts shared
through an activation. A version is one state of a contact (its values, or
a deletion) plus the versions it replaced. Its ID is a SHA-256 over all of
that and the event ID, so equal IDs mean equal history, and no version ever
changes. Importing a bundle adds the versions this log lacks. A set union
gives the same result for any order, repeat or restored backup. A version
nothing has replaced is a leaf. If the shown version has been built on, the
log moves to the newer one through the same `qso_revisions` path as a local
change. Leaves that differ are a conflict: the shown contact stays, both
sides are listed, and resolving adds a version that replaces every leaf.
No timestamp takes part. Local edits are already durable in `qsos`, and
the next export, import or check records the current state as a version, so
several edits between two exchanges travel as one. `docs/field-sync.md`
describes the workflow.

### Migrations

`schema_migrations(version, applied_at)` records applied scripts. `sql/001_init.sql` is version 1. Opening a database applies any missing version inside a transaction and records it. Opening twice is a no-op the second time. A later schema change is a new file, never an edit to a shipped script.

### Tables

`station_profiles` holds the operator's profiles. `qsos` holds one row per contact plus `adif_json` and `inserted_at`. Indexes cover call, and date plus time.

`qsos_fts` is an FTS5 external-content table on callsign, comment, `sig_info`, `my_sig_info`, and grid. The tokenizer is `unicode61` with `-` and `/` kept inside tokens, so a park reference and a summit reference stay one token, and diacritics are stripped. Insert, update, and delete triggers keep the index aligned with `qsos`. Search builds an FTS query from the same tokenizer `search_tokens` uses: each token is a quoted prefix (`"N0C"*`), combined with `AND`. An empty query returns the newest rows. `MemoryLogbook` implements the same token split as a substring match so tests do not need SQLite; the file is the production index.

`parks` and `summits` are the offline catalogs. The operator loads them. Lookup is by reference, search is `LIKE` with `%`, `_`, and `\` escaped. A miss does not block the QSO.

`qso_sources(source_key, qso_id)` (version 4) maps the identity of a contact that came from another app, or of a saved draft, to its row. See [Spot handoff and replay](#spot-handoff-and-replay).

`user_defs(name, type_indicator, value_spec)` (version 6) keeps the `USERDEFn` declarations from imported headers, one per field name; the first declaration wins. Export writes them back as `USERDEF1`, `USERDEF2` and on, so a user-defined field in a record is still declared. An import that declares a stored name differently says so and keeps the stored one.

`sync_jobs` is the durable copy of `SyncQueue`. The queue assigns ids. The table uses those ids (`INSERT … ON CONFLICT DO UPDATE`) so a restart rebuilds the queue with `SyncQueue::load`.

## Contest entry

`ContestSession` lives in memory next to the entry line. Scoring does not read the database.

The dupe key is call, band, and mode. The same call on another band is a new QSO. A repeat on the same band and mode is a dupe, scores nothing, and is still stored so the log shows it.

Multipliers are none, DXCC entity, state, or 4-character grid. Points are `points_per_qso` for each non-dupe. With a multiplier rule the total is points times the number of distinct multipliers. `check` answers before the row is logged, which is what the entry line paints as the operator types. `log` records the contact, dupe or not.

This is a general engine. A named contest is a definition file (`crates/fathomlogger-core/contests/`, see [contest definitions](contest-definitions.md)), not a new scoring crate.

`src-tauri/src/scoreboard.rs` tells the Contest Online ScoreBoard the score, as its "Online scoring XML specification" page describes it. `ContestSession::board` has the totals by band and kind of mode, `Desk::board_report` adds the entry's categories, and `web/Scoreboard.tsx` keeps the time. It is off for each new contest, and a refusal turns it off.

## Awards

`AwardTracker::observe` folds a QSO into slot maps. The boolean is "confirmed". A later unconfirmed copy does not clear a confirmation.

| Award | Slot | Total shown |
| --- | --- | --- |
| DXCC | ADIF entity number | none (the entity list is data, not a hard-coded count) |
| WAS | US state, only when the entity is empty or 291 | 50 |
| VUCC | 4-character grid | 100, the basic VHF award |
| WAZ | CQ zone 1–40 | 40 |
| IOTA | `AA-000` reference | none |
| POTA hunter | the other station's parks | none |
| POTA activator | the operator's parks | none |

`worked_set` is the unconfirmed-or-confirmed key set the spot list uses. Hunter parks are in that set. Activator parks are not, because a spot of a park means "this station is there", which is a hunter credit.

## Spots

`Aggregator` merges feeds that do not know about each other.

A new spot matches an existing row when the call is the same, the frequencies are within the tolerance (default 1 kHz), and the times are within the window (default 10 minutes). The row keeps every `SpotSource` (`Suite`, `TelnetDxCluster`, `Rbn`, `Pota`, `Sota`, `PskReporter`), increments a count, and keeps the newest payload. A spot outside the window or more than the tolerance away is a new row.

### Heard stations

The spot list lasts up to 60 minutes. The page shows the last 30 unless the operator chooses otherwise. When the operator turns on **Keep spotted stations and file transfers**, `Desk::keep_heard` also stores each report in the `heard` table (schema 010).

- One row is one stay. A report joins a row with the same source, receiver and call, within 1 kHz and 10 minutes. It moves the start or the end, so a replay changes nothing.
- Rows go 90 days after they were last heard, or when the operator deletes what a search finds.
- `src-tauri/src/reception.rs` asks PSK Reporter for 24 hours of reports by or of one call, on a press or every 30 minutes when that is ticked, and stores them the same way under the source `PSK Reporter`. An answer that broke off is refused whole, and the same question waits five minutes.
- The table never refers to a contact. Exports, uploads and shared field logs do not read it.
- What other apps report as station activity (API 1.10), such as a file transfer, goes to the `happened` table (schema 011) under the same switch and the same 90 days. A later report with the same id brings its row up to date, so a transfer is one row from start to end. It holds the file's name and the other station's call, never the contents or a position.
- While the operator names the antenna in use, a report by PSK Reporter that gives a signal also goes to `signals` with that antenna (schema 013), because a stay keeps only its last report. `antenna_stays` holds when each was in use, and is brought forward each minute while the window is open. `antenna.rs` in the core pairs them. Both go after 400 days.
- `Desk::activity` runs one search over contacts, heard stations and these reports. A date or minute finds any stay that touches it. `station:` and `operator:` find contacts only.

`expire` drops rows last heard more than the window ago.

`needs_for` compares the spot's entity, state, grid, zone, IOTA, and park with a `WorkedSet`. A missing slot is a `NeedKind`. The entry line turns that into the amber highlight. `AggregatedSpot::qsy` is the one-click request: frequency, mode, and call. Delivering it is a `SuiteEvent::Qsy`, not a serial write from the spot thread.

## Spot handoff and replay

A spot is evidence that a station was heard. `draft_from_spot` turns one into a `Draft` for the operator to review; nothing is saved until they confirm.

- The contact starts when the draft is made, not when the station was heard. The spot's age is a note on the draft.
- Frequency and mode come from the rig only when its last reading is fresh: no more than `CAT_FRESH_MS` (2 s) old and not marked stale by the station. Otherwise they come from the spot, and the draft says why (`NoRig`, `RigStale`). A dial more than 1 kHz from the spot adds `DialAwayFromSpot`.
- A `draft_request` (station API 1.9) is a contact the operator picked in another app. `draft_evidence` checks it. The window opens it in an empty entry line, or lists it under the line until **Open** or **Dismiss** when an entry is in progress. A retried request opens nothing twice. At most 10 wait, in memory only. It needs no spot setting, tunes nothing and saves nothing.
- A draft never changes after it is made. A new rig reading makes a new draft.

Every contact that arrives from outside the entry line is saved with `LogbookStore::insert_qso_once` under a `SourceKey`:

| Source | Key |
| --- | --- |
| Bus notice with an `event_id` (station API 1.2) | `event:{event_id}` |
| Bus notice without one | `contact:{CALL}\|{YYYYMMDD}\|{HHMM}\|{BAND}\|{MODE}` |
| Saved draft | `draft:{spot event_id}`, or `draft:{CALL}\|{Hz}\|{heard ms}` |

The first save of a key inserts the contact and the key in one transaction. A later save of the same key never overwrites a stored value, so a replay after a reconnect, a relay through the station, or a retried save leaves one contact. `reconcile` compares the offer with the stored contact:

| Offer | Result |
| --- | --- |
| Nothing new | `AlreadyStored { differs: false }`; nothing changes |
| No value disagrees, and it has fields the stored contact lacks | `Filled`; those fields are added in the same transaction |
| A field set on both sides disagrees, or the call, date or start time differs | `AlreadyStored { differs: true }`; the stored contact is kept and the offer is held in `qso_reviews` |

Fields outside the known set are compared one by one, by name: the same name with another value disagrees, and a name only the offer has fills. A field only one side has is not a disagreement. WSJT-X reports each contact twice under one id: `QSO Logged` with the frequency but no ADIF record, then `Logged ADIF` with the record but no frequency. The second fills the first, so the log keeps both the frequency and the lossless record, and nothing is held. The key is never reused for another contact.

`qso_reviews` (version 5) holds each disagreeing offer once, with the stored contact's id. `SqliteLogbook::reviews` lists them and `dismiss_review` drops one; neither touches the stored contact.

`fathomlogger profile DB` shows the default station profile and changes it: options not given keep their value, `--park` and `--summit` set the activation (`MY_SIG`/`MY_SIG_INFO`) and `--home` clears it. The window's settings drawer edits the same profile through `ProfileEdit` in `fathomlogger-core`, so both check values the same way and a refused value changes nothing. `parks import DB FILE.csv` and `summits import DB FILE.csv` load a catalog the operator already has, in one transaction. The header is the first row with a reference column (`reference`, or `SummitCode` for summits), so a title line above it is skipped; rows without a valid reference are skipped and reported. Nothing is downloaded. `parks search` and `summits search` match the reference, name and location.

`fathomlogger import DB FILE` checks every record first and imports nothing if one is not a valid contact. It stores each contact once under its fingerprint, so a second import of the same file, or a contact that also came over the bus without an event id, leaves one record; a record that differs from the stored one is held for `review`. `search DB [QUERY]` uses the FTS5 index, newest first. `export DB FILE` writes every contact, oldest first, with the fields it was imported with, and will not replace a file without `--force`. All three go through `spawn_logbook`.

`fathomlogger listen DB` connects to the station on loopback and stores each `qso_logged` with `ingest`. It sends nothing after its hello, so it never tunes or keys the radio. When the station is absent or drops, it retries every 2 s; the replay after a reconnect is stored once. `fathomlogger review DB` lists held offers next to the stored contact, and `--dismiss ID` drops one.

`fathomlogger-ipc` maps bus values: `contact` for `qso_logged` (the ADIF record wins when it parses to one contact), `spot_evidence` for `spot`, and `rig_reading` for `rig_state`. They read `event_id` and `utc_ms` from the notice. A sender on API 1.1 or older leaves them out, so its contacts fall back to the fingerprint and its spots to their arrival time.

## Sync queue

Targets: `Lotw`, `Qrz`, `ClubLog`, `Eqsl`, `Hrdlog`, `CallsignLookup`. Each will have its own switch. None is on by default. LoTW goes through TQSL (`src-tauri/src/uploads.rs`): `Desk::send_lotw` starts the waiting jobs whose record has the chosen `STATION_CALLSIGN`, writes one ADIF file in a private temporary folder, runs `tqsl -x -d -u -a compliant -l LOCATION FILE` without a shell, and settles every job by the code on TQSL's `Final Status` line. Codes 8 and 9 count as sent only when TQSL names duplicates and nothing out of date range. `<logbook>.uploads.json` keeps the program, location and call, and no password. QRZ Logbook, Club Log, eQSL and HRDLOG.net are reached over HTTPS (`src-tauri/src/services.rs`), with the system's own TLS and certificate list, TLS 1.2 or newer, no redirects and a 30 s limit. `uploads.json` keeps each account's call and nickname, and the secret is in the system's password store. `Desk::send_waiting` sends in batches and settles each contact by its own outcome: sent, refused, or later. Later covers a service that is away, a login it does not accept and an answer nobody documented; it ends the run and leaves the contacts queued. Five refusals in a row end it too. These services get only the fields in `SHARED_FIELDS`. There is no POTA target: schema 015 removed the one that only queued. `src-tauri/src/sending.rs` runs a queue when asked, and every 30 s sees whether a target set to send by itself is due. It takes only jobs two minutes old. `Outcome::Offline` (unreachable, HTTP 429 or 500 and up) is tried again; any other `Later`, or five refusals in a row, holds the target in `uploads.json` until a run the operator starts works. `services::fetch` gets confirmations: LoTW's `lotwreport.adi` from the last `APP_LoTW_LASTQSL` on, whole or not at all by `APP_LoTW_NUMREC`, and eQSL's inbox, whose built file is fetched only from eQSL's own server. `Desk::take_confirmations` reads both like a downloaded report, and the next fetch starts later only once that worked. `services::logbook` gets a whole logbook, from QRZ in pages of 250 by `AFTERLOGID` and from Club Log's `adif-export`. One cut short is refused. `LogFiles::keep_copy` keeps it in `<logbook>.logfiles.d/` as a log file like any other, so it marks what is worked and joins the log only when asked. Other logging programs are not queue targets either: `src-tauri/src/relay.rs` sends each contact that `Desk::log_in` or `Desk::ingest` stored as new, once, by UDP to loopback or private addresses in `<logbook>.programs.json`. `src-tauri/src/contestlog.rs` reads N1MM Logger+'s UDP messages on loopback, off by default. Contacts go through `Desk::ingest` under the key `n1mm-<its id>`, corrections through `Desk::follow` as revisions, and a deletion is only told. `src-tauri/src/parks.rs` reads the park site's spots and planned visits every two minutes while it is on, and `src-tauri/src/flora.rs` the WWFF site's spots, never more often than every 30 s. `src-tauri/src/phone.rs` sends spot alerts to Pushover and ntfy, off by default. The page gives it alert lines, and the shell decides who gets them. Keys and topics are only in the password store. Public lists (`src-tauri/src/lists.rs`) are kept as sorted lines in `<logbook>.lists/` and searched in place. A short or broken answer never replaces a good list, and a list changes a contact only through the lookup's fill switches. `each_line` reads one file of the FCC's archive as a stream, so nothing unpacked is held. `Lists::holder` gives who holds a US or Canadian call and the counties its ZIP code is in. `Bus::set_homes` lets the shell tell where a spotted station is at home, from kept answers and lists only. `Need::by` says whether a need is from the spot, the home, or perhaps not one at all. Callsign lookup (`src-tauri/src/lookup.rs`) is not a queue target. `Lookups` asks the services that are on, in order, until nothing is missing. A source that refuses the account is not asked again until the account changes or **Check** is pressed, and one that is away rests for a minute. `<logbook>.lookup.json` keeps the choices, `<logbook>.lookups.jsonl` the last 20,000 answers, and secrets are in the password store. `join` takes each part from the first source that has it, and no place from a source that contradicts an earlier one. `Lookups::fill` runs only in `Desk::log_in`, outside a contest. `Desk::fill_contacts` fills contacts already in the log from kept answers, as revisions.

```mermaid
stateDiagram-v2
  [*] --> Pending: enqueue
  Pending --> InFlight: begin
  RetryWait --> InFlight: begin
  InFlight --> Succeeded: succeed
  InFlight --> RetryWait: transient failure
  InFlight --> Failed: attempts exhausted
  InFlight --> Conflict: remote disagrees
  InFlight --> RetryWait: lease expired
```

Time is a millisecond clock the caller passes in. Tests do not sleep.

- `due` returns `Pending` and `RetryWait` whose `next_attempt_ms` has arrived. It does not return in-flight, succeeded, failed, or conflict jobs.
- `fail_transient` increments the attempt and waits `base * 2^(attempt-1)`. At `max_attempts` the job is `Failed`.
- `postpone` puts a job back without counting the try, for a service that cannot be reached. `refuse` makes it `Failed` at once, for one that will not take the contact as it is.
- `conflict` stores both sides (`ConflictNote`: summary, remote, local) and stops. The operator resolves it. The queue will not retry it.
- `reap` returns an `InFlight` job whose worker did not report before `started_at + lease`. The attempt counter stays put, because the try did not finish.

`SqliteLogbook::save_sync_job` and `sync_jobs` persist that state. The payload is the ADIF (or the call, for a lookup) the worker will send. The log row is not edited by a failed upload.

The job types live in `fathomlogger-core`, so `LogbookStore` can keep them; `fathomlogger-sync` re-exports them with the queue. The desk keeps one `SyncQueue`, read from `sync_jobs` on first use, behind a lock. After every write that stores, corrects, deletes or restores contacts it calls `SyncQueue::refresh` for each switched-on target. Refresh compares the ADIF the target would receive, without confirmation and upload-status fields, with the contact's latest job. It adds a job, updates a waiting one, or follows a sent or failed one with a new job. It leaves a conflict for the operator and withdraws waiting jobs for a deleted contact. The changed jobs are saved in one transaction (`save_sync_jobs`). Refresh is idempotent, so **Queue earlier** can run over the whole log to catch a contact whose queueing failed. A failure to queue never fails the save, because the log is the authority.

## Suite bus and the radio

One process on the machine owns the radio's COM port. `RigHub::claim` grants that ownership. A second claim, from another `SuitePeer`, fails with `RadioBusy`. `update` rejects a snapshot whose owner is not the current owner. `release` drops the claim. FathomCW, FathomDigital, or FathomModem can be the owner. FathomLogger then displays their frequency and mode and sends QSY as a request.

The shared `Bus` distributes `SuiteEvent` messages in process. The [station client](../crates/fathomlogger-ipc/src/lib.rs) connects over loopback and can return a standalone link. Relevant events include the following.

| Event | Meaning |
| --- | --- |
| `hello` | A peer is up, with its version |
| `rig_state` | Frequency, mode, and radio name from the owner |
| `qsy` | A request that the owner tune |
| `message_request` | A request that the owner send a CW message or play a recorded one (API 1.7) |
| `message_stop` | Stop a message request (API 1.7) |
| `draft_request` | Another app's operator asks to open a contact here (API 1.9) |
| `qso_logged` | A `QsoNotice` with contact details and an optional ADIF record |

A notice carries callsign, frequency in Hz, mode, grid, UTC time and reports. Its `adif` field is empty when the sender lacks a lossless record.

### Decodes

Station API 1.11 sends each decoded message as `Decode` and what each program is doing as `DecoderState`. `Bus` puts a message on the row of the station that sent it, next to the spot of the same event, and drops one marked as repeated. A message without a call has no row. Messages reach the page in batches (`decodes`), and bursts of spots redraw the list at most every 400 ms. The shell keeps the last 1,000 messages for a page that opens later. The list of stations heard this session is only in the page.

A station that calls the operator, or that a decoder is set to, passes every rule. Limits on signal, time error and audio range apply only to rows that have a decode.

### WSJT-X UDP

Third-party programs that speak the WSJT-X datagram protocol are a second ingress. The codec follows the layout documented in that program's network message header:

- Big endian.
- Magic `0xadbccbda`, then a schema number, then a message type.
- Schema 2 and later are accepted. Schema 1 is rejected. This crate writes schema 3.
- `utf8` is a `QByteArray`: a `u32` byte length, then the bytes. A length of `0xffffffff` is a null and becomes an empty string.
- `QDateTime` is a Julian day (`i64`), milliseconds since midnight (`u32`), and a timespec byte (`0` local, `1` UTC, `2` offset plus an `i32` second offset). A time-zone id (timespec 3) is rejected rather than parsed wrongly.
- Unknown message types are returned as `Unknown` and not parsed, which is the compatibility rule: new types are ignored.
- Extra fields at the end of a known message are ignored. A short Status or Heartbeat still yields the fields that were present. A schema 2 heartbeat with no maximum-schema field is treated as maximum schema 2.

Decoded messages:

| Type | Code | Use |
| --- | --- | --- |
| Heartbeat | 0 | Presence and schema |
| Status | 1 | Dial frequency and mode for the rig hint |
| Decode | 2 | A decode the spot list can show |
| QSO Logged | 5 | A contact, with UTC clock fields recovered from the Julian day |
| Close | 6 | The program is going away |
| Logged ADIF | 12 | An ADIF record the `fathomlogger-adif` parser turns into a `Qso` |

The CLI test decodes a Logged ADIF datagram and parses it with the ADIF crate. That is the ingestion seam: the codec does not know about QSOs, and the ADIF crate does not know about UDP. The shell, or the test, joins them.

## Failure and privacy

- Validation failures never reach the database. `insert_qso` calls `validate` first.
- A storage error is a string on `StoreError::Storage`. The UI shows it and keeps the uncommitted entry.
- Sync failures stay on the job. They do not delete or rewrite the QSO.
- A conflict keeps both payloads until the operator picks one.
- No target, spot source, or lookup runs unless it has been enabled. The scaffold ships with none of them connected.
- Bind addresses are `127.0.0.1` only, with one exception: sharing the club log over a network, which the operator turns on, opens one private address over TLS (see [field-sync.md](field-sync.md#share-over-a-private-network)). The logger still runs when the rest of the suite is absent.
- There is no telemetry.
- Callsigns in tests and docs are the fictional set in [CONTRIBUTING.md](../CONTRIBUTING.md). The example grid is `FN31`.

## Desktop shell

`src-tauri/` is the Phase 2 window. It has its own Cargo workspace on the stable toolchain so it can follow Tauri, and it depends on the engine crates by path.

`Desk` holds the one `LogbookHandle`. The commands `logbook_info`, `check_entry`, `log_entry`, `search_log`, `import_adif` and `export_adif` call it, so the window never opens SQLite. The logbook is `default_logbook_path()`: `FATHOMLOGGER_DB` when set, otherwise `logbook.sqlite` in the platform's application data folder. `fathomlogger path` prints it.

Commands that touch the log are `#[tauri::command(async)]`, so they run beside each other and never on the window's own thread. An import of a large file does not freeze the window, and logging goes on during it. Commands that log or change contacts hold `Desk::turn`, so they run one at a time. An import does not hold it. `renew_needs` reads the whole log after a change and also runs in the background.

`check_entry` runs on every keystroke. It returns the band, the problems by field, and the stored contact that makes the line a dupe: the same call, band and mode within `DEFAULT_DUPE_MINUTES` (30). `build_qso` fills station call, operator, grid, power and activation from the default profile; a reference typed on the line wins. `log_entry` stores the contact with `insert_qso_once` under its fingerprint, so a later import of the exported file leaves one record. A dupe is refused until the operator presses Enter a second time.

`bus.rs` keeps the window's link to the station on loopback (`station_addr()`, 127.0.0.1:7311 by default). It connects at startup and retries every 2 s; without a station the window works as before and lists no connected apps. On the link it:

- Follows the radio chosen under Settings → Radio when the station has several. The choice is kept in `radio.json` beside the logbook. While that radio's station is not running the window has no radio; it never takes the dial of another one. From the other radios' stations it takes only contacts, drafts and spots, and it asks them for nothing.
- Stores each `qso_logged` through `Desk::ingest`, the same `ingest` and source keys as `fathomlogger listen`, so a replay or a contact also stored by `listen` leaves one record. The page hears `logged` and refreshes the log.
- Sends `diagnostics_request` every 5 s, when the station speaks API 1.1, and shows the other clients in `StationReport::clients` as the top bar's connected apps. The station does not relay other clients' hellos, so this is how the window learns who is there.
- Takes the dial from `rig_state` and staleness from `cat_health`. When a radio is open (`radio` is not `none`) and the reading is not stale, the entry line's frequency and mode come from it and become read-only; its owner gets the amber ring.
- Puts `spot` events into an `Aggregator` as `SpotSource::Suite`, only while the operator has turned bus spots on in the drawer (off by default, remembered in the page). Rows older than 60 minutes go; each row is marked a dupe by the entry line's rule.
- Sends `qsy` for Ctrl+Enter on a spot, only when a radio is open. `web/destination.ts` chooses: the station's radio, then the program that `src-tauri/src/holder.rs` follows (N3FJP's API or Commander's directives, both TCP, off by default, loopback or private addresses), then `decoder_setup` (API 1.12) to a decoder program on that band and mode that is not set to transmit, a followed one first. With none, the page copies the call, frequency and mode into the entry line and nothing is sent.
- Sends `message_request` for F1 to F8, only when the station speaks API 1.7. The page fills the CW template from the entry line, or names a recording for phone; `send_message` checks it with `MessageRequest::problem` and refuses with no station or an older one, so nothing waits to go out later. A request that has waited in the link's channel for more than 2 s, such as across a reconnect, is dropped, never sent late. While the operator types over the call of a CW message that is not over, and only when they turned that on, it sends `message_change` with the whole new text (`web/follow-call.ts`); the `text` in `message_state` says what really goes out. Esc within a minute of a message sends `message_stop` for every message the logger asked for. The station relays both; the app that sends for the station owner decides whether to key, under its own lease.
- Links to the stations of the other radios on this computer. They take contacts, drafts and spots from there. They are asked to tune for a scan, and to tune and send for the second entry line in `web/two-radios.ts`. A message for a radio that is gone goes nowhere, and a stop goes to every one.
- Reads `message_state` (API 1.35) for the last message it asked for. Contest mode in `web/contest-mode.ts` needs it for a repeated CQ: the next one goes out only after the sender says that the one before was sent, and a pause. The mode and the repeat are kept nowhere, so both are off at every start.

It sends nothing else after its hello: no claim, no dial or split request, no PTT. On exit it sends `bye`.

`web/` is the React tree. Run in a browser without Tauri, `api.ts` falls back to an in-memory preview backend and the top bar says **Preview**; nothing is saved. The preview pretends FathomCW is on the bus with no radio open, and offers three fictional spots when bus spots are on.

### Street map

`streets.rs` asks OpenFreeMap for pieces of the street map and keeps them in `streets.sqlite` beside the logbook, never in it. The file is made with the first piece. Every request goes through `services::agent`, so **Stay offline** holds it back, and at most four run at once. An area has at most 1,000 pieces and 48 MB and is only downloaded when the operator asks, within [OpenFreeMap's terms](https://openfreemap.org/tos/). Pieces outside of areas make room for newer ones above 200 MB, and one older than 60 days is asked for again when it is shown. `@fathom/map` reads and draws them. `web/backdrop.ts` puts them over the relief of `@fathom/map/relief-map`, for the window and for `ScreenFeed`.

### Map as video

`fathomlogger-video` turns pictures into H.264 in an MPEG transport stream, for programs on the same computer and, when the operator chooses it, for a TV. It listens on 127.0.0.1, or on one private address without encryption, from port 7350 up, and answers two addresses that hold a random part of 24 characters: one endless stream, and a playlist with pieces of two seconds for HTTP Live Streaming. Everything else gets no answer with content. The random part is in `video-key` beside the logbook. The window draws the map and the list and hands over a PNG at most every two seconds; a picture of another size is refused. The encoder, openh264, is built from source on every system and runs only while somebody watches.

`fathomlogger_video::dlna` finds players with one UPnP search when the operator asks for it, and tells those that were chosen to play the stream through their AVTransport service. It reads at most 256 KB from a player, takes no document type in its XML, and never follows an address to another computer than the one that answered.

### Voice

`sound.rs` holds the arithmetic: one channel at 16 kHz, levels, a microphone's filters, trimming and WAV files. `voice.rs` holds the settings, the last minutes, the recordings and the messages, and one thread (`Engine`) that has the sound cards open through `fathom-audio`. The thread compares what is open with what is wanted every 25 ms, so a switch in the panel or a replay that ends closes its device.

The module has no access to the station link, so nothing in it can ask for a transmission. `arm_vox` in `main.rs` and `Bus::vox` do that: the page renews the arming every 4 seconds, so a window that hangs or closes lets it lapse, and only a press of the button arms it again. While it is armed, `Voice::hush` closes the speaker and `hushAlerts` holds back alert sounds. It takes one thing from the bus: the names of the cards the station plays on (`audio` events), which it then refuses to play on. It also refuses the card it listens to. The tests run the thread's steps against stand-in cards.

Recordings are `<logbook>.voice/*.wav` with a list in `clips.json`. Messages are `<logbook>.voice/messages/<OPERATOR>/<name>.wav`. Neither is in the logbook, so no export, backup or shared log can carry them. A recording names its contact by the row's number and belongs to it only within a day of its date.

Speech is written down by a program the operator picks in the file dialog. It is started without a shell, with the file's name as an argument, and stopped after ten minutes.

## What the shell is allowed to do

The window may:

- Send `Qso` values and search strings to `LogbookHandle`.
- Hold a `ContestSession` and an `AwardTracker` fed by the rows the handle returns.
- Hold an `Aggregator` fed by the spot thread.
- Publish and subscribe to `SuiteEvent`.
- Claim the radio only when the operator says this app is the owner, and only when `claim` succeeds.

It may not:

- Open `Connection` on the UI thread.
- Open a serial port while `RigHub` reports another owner.
- Turn on a sync target or a spot source by default.
- Drop `adif_fields` on import or export.

## What the station panel hears

A station with API 1.16 gets a short report of this log's own records: how many contacts wait to be uploaded or were refused, how the shared log stands, and whether the backup is whole (`Desk::health`, `Live::health`). It is looked at every 20 seconds and sent when it changes, or every five minutes so its times stay true. It holds counts and plain sentences. No contact, call, account or folder is named. The station shows it on its panel and passes it to no other app.
