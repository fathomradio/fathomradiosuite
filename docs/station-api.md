# Station API

`fathom-stationd` listens on `127.0.0.1:7311`. Each message is a `FIPC` frame: the four bytes `FIPC`, frame version `1`, a flags byte, a big-endian `u32` length, and a JSON object whose `type` names the event in snake case. `fathom-ipc` reads and writes these frames, and `fathom-client` is the application side.

## Versions

The station and each client announce an API version, `major.minor`. The current version is `1.49`. The minor number is a number, so `1.13` is newer than `1.9`.

- The client's `hello` and the station's `welcome` carry `"api": {"major": 1, "minor": 4}`. A 1.0 peer leaves the field out, and a peer that receives no version treats the other side as 1.0. Older peers ignore the field.
- Peers with the same major version talk. A station turns away a client of another major version with a `fault` that names both versions, and closes the connection. A client given a `welcome` from another major version returns a standalone link with the same reason.
- A minor version only adds events and fields. The station sends a 1.1 event only to clients that announced 1.1 or later, so a 1.0 client never sees one. A field added to an existing event is optional, and older peers ignore it.
- `fathom-ipc` skips an event whose `type` it does not know, rather than failing the read. `SuiteEvent` is `#[non_exhaustive]`, so a `match` on it needs a wildcard arm.

| Version | Adds |
| --- | --- |
| 1.0 | `hello`, `welcome`, `bye`, rig state, claims, dial and split, the PTT lease, spots, QSOs, audio, faults |
| 1.1 | `api` in `hello` and `welcome`; `cat_health`; `diagnostics_request` and `diagnostics` |
| 1.2 | `event_id` and `utc_ms` in `spot` and `qso_logged`; see [Event identity](#event-identity) |
| 1.3 | `map_observation`; see [Map observations](#map-observations) |
| 1.4 | Peers `fathom_satellite` and `fathom_sdr`; see [Peer names](#peer-names) |
| 1.5 | `path` and `footprint_km` on map observations; see [Map observations](#map-observations) |
| 1.6 | `point_request`; see [Pointing requests](#pointing-requests) |
| 1.20 | `forwards` in the diagnostics report; see [Copies for other programs](#copies-for-other-programs) |
| 1.7 | `message_request` and `message_stop`; see [Message requests](#message-requests) |
| 1.8 | `clock` in the diagnostics report; see [Clock reference](#clock-reference) |
| 1.9 | `draft_request`; see [Draft requests](#draft-requests) |
| 1.10 | The tracking lease (`tracking_request`, `tracking_grant`, `tracking_step`, `tracking_release`, `tracking_end`), `rotator_state`, and `tracking` and `rotator` in the diagnostics report; see [Tracking lease](#tracking-lease). `activity`; see [Activity](#activity) |
| 1.11 | `decode` and `decoder_state`; see [Decoded text](#decoded-text) |
| 1.12 | `decoder_setup`; see [Filling in a decoder](#filling-in-a-decoder) |
| 1.13 | `voice_state` and `vox_arm`; see [Voice sending](#voice-sending) |
| 1.14 | `uplink` in the tracking lease; see [Uplink](#uplink) |
| 1.15 | An app can send its own `decode` and `decoder_state`; see [Decoded text](#decoded-text) |
| 1.16 | `app_health`, `health` for each client and `setup` in the diagnostics report; see [Station panel](#station-panel) |
| 1.17 | `tx_stopped` in the diagnostics report; see [Station panel](#station-panel) |
| 1.18 | `station_grid`, the grid square from a GPS receiver; see [Station grid](#station-grid) |
| 1.19 | `pointing` in the diagnostics report; see [Pointing requests](#pointing-requests) |
| 1.21 | `decoders` and `events` in the diagnostics report; see [Station panel](#station-panel) |
| 1.22 | `decoder_wanted`; see [Which mode reads a signal](#which-mode-reads-a-signal) |
| 1.23 | Peer `plugin`, for programs that are not part of the suite; see [Plugins](plugins.md) |
| 1.24 | `radio_keyed`; see [Tracking lease](#tracking-lease) |
| 1.25 | `radios` in the diagnostics report; see [Several radios](#several-radios) |
| 1.26 | `set_second` and `swap_dials`, and `second` in the diagnostics report; see [The second dial](#the-second-dial) |
| 1.27 | `by_hand` and `talk` in `vox_arm`, and `by_hand` and `takes_hand` in `voice_state`; see [Voice sending](#voice-sending) |
| 1.28 | `station_identity`, the operator's callsign, grid and height; see [Station identity](#station-identity) |
| 1.29 | `extras` in the diagnostics report; see [More of the radio](#more-of-the-radio) |
| 1.30 | `activity` and `activity_failed` among the `events` of the diagnostics report; see [Activity](#activity) |
| 1.31 | `broadcast` in the clock report; see [Time heard by radio](#time-heard-by-radio) |
| 1.32 | `lookup_request` and `lookup_answer`; see [Lookups](#lookups) |
| 1.33 | `power_request` and `power_answer`; see [Transmit power](#transmit-power) |
| 1.34 | `interlocks` in the diagnostics report; see [Interlocks](#interlocks) |
| 1.35 | `message_state`; see [Message requests](#message-requests) |
| 1.36 | `contest_state`; see [Contest](#contest). `exchange_sent` and `exchange_rcvd` in a [draft request](#draft-requests) |
| 1.37 | `band_markers`; see [Stations on the waterfalls](#stations-on-the-waterfalls) |
| 1.38 | `station_stop`; see [Station panel](#station-panel) |
| 1.39 | The `kind` `digital` of a `message_request`; see [Message requests](#message-requests) |
| 1.40 | `meters` in the diagnostics report, and the events `rule_done` and `rule_stopped`; see [Rules](#rules) |
| 1.41 | `can` in the `extras` of the report; see [What the radio can do](#what-the-radio-can-do) |
| 1.42 | `amplifier` in the report and `tuner` in its `extras`; see [Amplifier and tuner](#amplifier-and-tuner) |
| 1.43 | `station_selected`, see [Picked station](#picked-station), and `units` and `theme` in `station_identity` |
| 1.44 | `message_change` and the `text` in `message_state`, see [Message requests](#message-requests) |
| 1.45 | `voice_sound` and `takes_sound` in `voice_state`, see [A live voice](#a-live-voice) |
| 1.46 | `log_request` and `log_answer`, see [The log](#the-log) |
| 1.47 | `signals_heard`; see [Signals a receiver hears](#signals-a-receiver-hears) |
| 1.48 | `mode` in `message_request`, see [Message requests](#message-requests), and `takes_parts` in `voice_state`, see [Voice sending](#voice-sending) |
| 1.49 | `tune_request` and `tune_answer`, `ptt_audio`, and `cw_pitch_hz` in `rig_state`; see [Tuning requests](#tuning-requests) |

Versions add fields and events, and code outside this repository may need a small change for each. With 1.1: a `SuiteEvent::Hello` or `SuiteEvent::Welcome` built in the app's own code (usually a test fake) needs `api: None`, and an exhaustive `match` on `SuiteEvent` needs a wildcard arm. With 1.2, a `SpotNotice` or `QsoNotice` built in the app's own code needs `event_id` and `utc_ms`; `String::new()` and `None` keep the 1.1 behaviour. With 1.3, code that checks `ApiVersion::CURRENT` sees `1.3`, and a `match` on `SuiteEvent` already has the wildcard arm 1.1 required. With 1.4, an exhaustive `match` on `SuitePeer` needs arms for `FathomSatellite` and `FathomSdr`. With 1.5, a `MapNotice` built in the app's own code needs `path` and `footprint_km`; `..MapNotice::default()` fills them with nothing. With 1.6, code that checks `ApiVersion::CURRENT` sees `1.6`; nothing else changes for an app that does not point antennas. With 1.7, code that checks `ApiVersion::CURRENT` sees `1.7`; nothing else changes for an app that does not send messages. With 1.8, a `StationReport` built in the app's own code (usually a test fake) needs `clock: None`. With 1.16, it also needs `setup: None`, and a `ClientReport` needs `health`. With 1.17, a `StationReport` needs `tx_stopped: false`. With 1.21, it needs `decoders: Vec::new()` and `events: Vec::new()`. With 1.25, it needs `radios: Vec::new()`, with 1.26 `second: None`, with 1.29 `extras: None`, and with 1.34 `interlocks: Vec::new()`. With 1.40, it needs `meters: None`. With 1.41, a `RadioExtras` needs `can: None` or `..Default::default()`. With 1.42, a `StationReport` needs `amplifier: None` and a `RadioExtras` `tuner: None`. With 1.43, a `StationIdentity` needs `units` and `theme`; `..Default::default()` keeps both empty. With 1.31, a `ClockReport` needs `broadcast: None`. With 1.49, a `RigSnapshot` needs `cw_pitch_hz: None` or `..Default::default()`.

## Event identity

From 1.2, `spot` and `qso_logged` may carry two optional fields. A peer that leaves them out sends 1.1 JSON, and a 1.1 peer ignores them.

| Field | Meaning |
| --- | --- |
| `event_id` | Stable identity of the observation or contact. The same contact keeps the same id when it is sent again, relayed, or replayed after a reconnect. Absent or empty when the sender has none |
| `utc_ms` | UTC milliseconds since the Unix epoch when the station was heard or the contact started. Absent when unknown |

A receiver that stores events, such as a logger, keys on `event_id` so a replay leaves one record. With no `event_id`, it falls back to its own fingerprint (call, band, mode and time).

- `fathom_ipc::new_event_id()` gives a fresh random id, for an observation made once, such as a decode.
- `fathom_ipc::derived_event_id(namespace, parts)` gives a stable id from the fields that define the event, for a source that can send the same event twice. `fathom-stationd` derives the id of a WSJT-X contact from call, date, start time and mode, so the `QSO Logged` and `Logged ADIF` datagrams for one contact share an id.

### Decoder datagrams on the station's UDP socket

When `--wsjtx-udp` is set, `fathom-stationd` reads datagrams only from loopback senders and acts on them like this. No datagram keys the radio, tunes it, or asks for the PTT lease.

`--wsjtx-udp 239.255.0.1:2237` listens to a multicast group instead of one address, so that other programs on this computer hear the same decoder. The group begins with `224.0.0` or `239`. Set the same group and port as the UDP server in the decoder program, and its outgoing interface to loopback. The station joins the group on the loopback network only. It hears nothing from other computers.

**Connect decoder…** on the [station panel](#station-panel) finds WSJT-X and JTDX on this computer and shows where each sends its decodes, also for a copy that was started with a name of its own. **Save and restart** keeps a [setup](#saved-setups) that listens there, and the station starts again with it, receive only.

- The address comes from the program's own settings file. The file is only read, and nothing in it is changed.
- A name such as `localhost` is looked up first. An address on another computer is refused, and so are one that another program uses and one that the station sends [copies](#copies-for-other-programs) to. The panel says why and what to change.
- The panel can name a program and never an address.

| Type | Station action |
| --- | --- |
| Status (1) | `dial` event with `source: wsjt_x`. The radio is not tuned. From 1.11 also `decoder_state`, when it changed. |
| Decode (2) | `decode` event (1.11), and a `spot` event with the same fresh id. The spot's `mode` is the name the program gave in its Status, and its time is the start of the period. `call` is the station that sent the decode: the call after `CQ`, `QRZ` or `DE` and any modifier, else the second word of a directed message. A decode with no callsign, such as free text, or one the program sends again, is not a spot. |
| WSPR Decode (10) | `decode` event (1.11). It is not a spot. |
| Clear (3) | `clear_decodes` event. |
| QSO Logged (5), Logged ADIF (12) | `qso_logged` event with the shared contact id. |
| Reply (4) | `spot` event with a fresh id, quoting the decode a companion picked, for the operator to review. `call` follows the Decode rule. It starts no contact and no transmission. |
| Heartbeat (0) | Keeps the program's state. A program quiet for a minute is taken as closed. |
| Close (6) | `decoder_state` with `closed` (1.11). |
| Replay (7), Halt Tx (8), Free Text (9), Location (11), Highlight Callsign (13), Switch Configuration (14), Configure (15) | None. They ask a decoder program to change its own state, and the station is not that program. A Free Text with `send` set sends nothing. |
| Any other type | None. |

A station built before 1.2 drops both fields when it relays an event.

### Copies for other programs

`--wsjtx-forward NAME=ADDR:PORT` sends copies of what the decoders report to a clock, a dashboard or another station. Repeat it for up to eight destinations. Each is an address on this computer or a private network, or the name of a computer that has one, such as `clock.local:2237`. A name is looked up while the station runs, again every minute, and never holds the station up. Internet, group and broadcast addresses are refused, and so is the address the station itself listens on.

- Heartbeat, Status, Decode, WSPR Decode, Clear and Close are passed on byte for byte. A Reply is not, because the program that gets it may answer the station it names. The other requests to a decoder and both contact types are not passed on either. The logger is the one that sends contacts to other programs.
- The copies leave from a socket of their own that is never read, so a destination cannot control a decoder or the station through it.
- The same datagram is passed on once in two seconds. Two stations that send to each other therefore fall silent instead of repeating a report without end.

`StationReport.forwards` (1.20) lists each destination with its `name`, `addr`, how many datagrams were `sent`, `last_ms` since the last one, and the `problem` when it was not sent. A redacted report leaves out names and addresses. The panel shows the same.

## Peer names

A peer name a reader does not know makes it fail on the whole frame, and a failed diagnostics report drops its connection. From 1.4 the station checks each event before sending it. An event that names a peer newer than the client's API, such as a spot from `fathom_satellite` sent to a 1.2 client, is not sent to that client. A diagnostics report for an older client leaves out clients it could not name. `SuitePeer::since` gives the first version that knows each name, and `SuiteEvent::readable_by` makes the same check before sending.

A 1.4 app that says hello to a station older than 1.4 is not understood and runs standalone. Satellite and SDR need a 1.4 station.

From 1.23 a program that is not part of the suite calls itself `plugin`. It may listen, report and ask the operator, and the station refuses everything else. [Plugins](plugins.md) says how to write one.

## Map observations

From 1.3 an app publishes items for FathomMap as `{"type": "map_observation", "observation": {...}}`. The station relays each one unchanged to every client that announced 1.3 or later, including the sender. Older clients never receive it.

| Field | Meaning |
| --- | --- |
| `event_id` | Stable identity, required. A replay or retry keeps it, so the map keeps one item |
| `layer` | Map layer, required: `aprs`, `satellite`, `sdr`, or another overlay name |
| `label` | Text to show, required, usually a call or object name |
| `source` | Publishing app, required, such as `fathomsatellite`. A string, not a peer, so older readers never meet an unknown peer name |
| `utc_ms` | UTC milliseconds of the observation. Absent when unknown; the map then shows the item as stale |
| `lat`, `lon` | Reported position in degrees. Both or neither |
| `precision_km` | Uncertainty of the position |
| `locator` | Maidenhead locator, drawn as its cell when there is no position |
| `freq_hz` | Frequency, shown only. Selecting an item never tunes |
| `predicted` | A prediction, such as a satellite pass, rather than something heard |
| `path` | From 1.5. A line to draw, such as a ground track: `[lat, lon]` pairs in order, at most 1024. The map splits it where it crosses the edge |
| `footprint_km` | From 1.5. Radius of a coverage circle around `lat` and `lon`, in kilometres along the ground, above 0 and at most 20015 |

A position comes only from what the source reported or from a locator. A callsign never places an item. The station answers a notice with an empty `event_id`, `layer`, `label` or `source`, half a coordinate, a coordinate or path point out of range, a path over 1024 points, or a footprint without a position or out of range with a `fault` to the sender and relays nothing. `MapNotice::problem` gives the same answer before sending. A 1.3 or 1.4 reader ignores `path` and `footprint_km` and still shows the point.

A satellite that is above the operator's horizon is reported as a `satellite` item with `predicted` set, `utc_ms` at the present, a `footprint_km`, no `path`, and the satellite's plain name as its `label`. Send it again at least every 30 seconds while the satellite is up, with the same `event_id`. FathomLogger offers such names for a contact and drops one after a minute without a report. An item with a `path` is a whole pass and is never taken as up now.

## Picked station

From 1.43 an app says which station the operator picked with `{"type": "station_selected", "selection": {"call": "K1ABC", "grid": "FN42", "freq_hz": 7020000, "mode": "CW"}}`. Only `call` is required. The station fills in `client` and relays it to every other client at 1.43 or later.

- Send one when the operator picks a station, such as a spot, a decoded call or a pin on the map. A call that was only heard, or that a program chose by itself, is not picked.
- An app that gets one may show what it knows of that station. It does not tune, log, call, turn an antenna or write over what the operator typed.
- Never say again what came from another app. Two apps would answer each other without end.
- Following is a choice of the operator in each app.

## Pointing requests

From 1.6 an app can ask the station owner to point an antenna with `{"type": "point_request", "request": {...}}`. Send one only from an explicit operator action, such as FathomMap's `PointButton`. Selecting an item never sends one.

| Field | Meaning |
| --- | --- |
| `request_id` | Stable identity, required. A retry keeps it |
| `target` | What to point at, required, such as a call, grid or satellite name |
| `azimuth_deg` | Bearing from the station, degrees from true north, at least 0 and under 360 |
| `elevation_deg` | Elevation for an az/el rotator, −90 to 90. Absent for azimuth only |
| `lat`, `lon` | The target's position, when known. Both or neither |
| `long_path` | The azimuth is the long path |
| `client` | The asking client. The station sets it from the connection and ignores what the sender wrote |

A request by itself never moves equipment. The station relays it to every client that announced 1.6 or later, including the sender. Older clients never receive it. A request with an empty `request_id` or `target`, an azimuth or elevation out of range, or a bad or half coordinate gets a `fault` back to the sender and is relayed to no one. `PointRequest::problem` gives the same answer before sending.

A station with a rotator (`--rotctld` or `--rotator`) and a panel also puts the request on the [station panel](#station-panel) for one minute. The panel shows the bearing, where the antenna is, and where it would turn and which way. **Turn** turns it there once. **Ignore** drops the request. While it turns, **Stop** stops it at once. A newer request replaces one that waits, and never a turn.

- The antenna takes the shortest way within `--rotator-limits` and never crosses a stop. With overlap, such as `0-450`, it can go past north. `-180-180` is for a rotator that counts from south.
- An elevation past the limits is taken to the nearest one allowed. A request without one keeps the elevation.
- A bearing outside the limits cannot be turned to, and neither can any while the rotator is not answering.
- The turn ends when the antenna stands still within 3 degrees of where it should be, when the rotator stops answering or refuses, after 3 minutes, and when the operator allows an app to use the rotator. The antenna then stays where it is, and nothing starts it again.
- While an app has the rotator, or asks for it, a pointing request is only relayed.

`pointing` in the diagnostics report has `id`, `client`, `target`, `azimuth_deg`, `long_path`, `to` (the angles commanded), `turning`, `over`, `note` and `left_ms`. The report for a support request leaves out the target and the angles.

## Message requests

From 1.7 an app can ask the station owner to send a CW message or play a recorded voice message with `{"type": "message_request", "request": {...}}`. Send one only from an explicit operator action, such as a contest function key, or as the [repeated CQ](#a-repeated-cq) below.

| Field | Meaning |
| --- | --- |
| `request_id` | Stable identity, required. A retry keeps it |
| `kind` | `cw` (the default) or `voice`. From 1.39 also `digital`, for the digital mode that the sending app is set to. The station relays that one only to clients at 1.39 or later |
| `text` | Required, at most 200 characters, no control characters. For `cw`, the text to send with any substitution done: letters, digits, space, `.,?/=+-'():;@"!&_$`, and `<` `>` around a prosign such as `<AR>`. For `voice`, the name of a recorded message, such as `cq`, or `N0CALL/cq` for an operator's own. For `digital`, the text as it is; the sending app refuses what its mode cannot carry |
| `wpm` | CW speed, 5 to 60. Absent keeps the sender's own |
| `mode` | From 1.48, for `digital`: the mode the text is meant for, by its ADIF name such as `RTTY` or `PSK31`. An app that is set to another mode refuses it. Absent for whichever mode is set. An older app does not look at it |
| `label` | The key or button that asked, such as `F2`, for the owner's display |
| `client` | The asking client. The station sets it from the connection and ignores what the sender wrote |

`{"type": "message_stop", "stop": {"request_id": "..."}}` stops that request, or with no `request_id` every request from the sender. The owner stops at once and drops anything queued behind it.

The station keys nothing for a request. It relays requests and stops to every client that announced 1.7 or later, including the sender. Older clients never receive them. The app that sends for the station owner decides whether to act. It takes the PTT lease like any other transmission, under the key guard and watchdog, and releases it when the message ends or stops. The station keeps no queue, so a client that connects later never sees an earlier request. An owner never resumes a message after a reconnect. A request with an empty `request_id` or `text`, text that is too long, has a control character or, for CW, has a character Morse cannot send, or a speed out of range gets a `fault` back to the sender and is relayed to no one. `MessageRequest::problem` gives the same answer before sending.

From 1.35 the app that sends tells what became of a request with `{"type": "message_state", "state": {...}}`. The station relays it to clients at 1.35 or later and keys nothing for it. Without `message_state` from an older sender, take it that nothing is known.

| Field | Meaning |
| --- | --- |
| `request_id` | The request, required. Look only at your own |
| `phase` | `sending`: it is on the air. `sent`: it went out whole and the radio is unkeyed. `stopped`: it ended early, or was dropped while it waited. `refused`: it was never taken, for instance because sending is not armed |
| `note` | Why, for `stopped` and `refused`. With `sending`, why a change was not taken, or what the app waits for before it is on the air, such as its next period |
| `text` | From 1.44, the text that goes or went out, with every change that was taken. Absent when the sender does not tell |
| `client` | The app that sends. The station sets it from the connection |

From 1.44 a CW message can be changed while it waits or is on the air: `{"type": "message_change", "change": {"request_id": "...", "text": "K1ABC 5NN MA"}}`. `text` is the whole message as it should be, under the same limits as before. The station relays it to clients at 1.44 or later. The app that sends takes a change only when it comes from the client that asked for the message, when what went out already is the start of the new text, and when the new text fits into the time the transmitter was asked for. The character on the air is finished. It answers with `message_state`, phase `sending`, and the `text` that goes out now. When it did not take the change, that is the text as it was, and `note` says why. A change never starts a message and never keys the radio again. Send one only for something the operator changed, such as a corrected call.

### A repeated CQ

An app in contest mode may send the same CQ again without a new key press. All of these hold:

- The operator turned it on in this session. It is off at every start and is not a saved setting.
- An operator's key press starts each run of CQs. The app never calls a station, answers one, logs, tunes or starts again by itself.
- The next CQ waits until the one before is `sent` and a listening pause is over. A request that is `stopped` or `refused`, or that nobody answers, ends the run.
- Typing in the entry line, any stop, and a change of frequency, mode or operator end the run at once. So does losing the station or closing the app.
- A run ends by itself after a set number of CQs with no key pressed, so that a station nobody attends falls silent.

The station's arming, lease, key guard and watchdog apply to each CQ as to any other message.

## Contest

From 1.36 the logger tells which contest the operator works in with `{"type": "contest_state", "state": {...}}`, on every change and at least every 5 seconds. The station takes it only from FathomLogger, relays it to clients at 1.36 or later, and keeps none of it.

| Field | Meaning |
| --- | --- |
| `contest` | ADIF contest id, such as `ARRL-FIELD-DAY`. Absent for none |
| `exchange` | The exchange to send with the next contact, without a report. A serial number is already counted up |
| `unassisted` | The operator enters without assistance |
| `client` | The logger. The station sets it from the connection |

## Stations on the waterfalls

From 1.37 the logger tells which stations it lists, so that every waterfall marks the same ones, with `{"type": "band_markers", "list": {"markers": [...]}}`. The station takes it only from FathomLogger, relays it to clients at 1.37 or later, and keeps none of it. No device on the network gets it.

Each list takes the place of the one before. The logger sends it on a change and at least every 5 seconds, with at most 200 stations, those nearest the dial. It is empty when no spot may show, such as in an unassisted entry. An app that hears nothing for 15 seconds clears its markers.

| Field of a marker | Meaning |
| --- | --- |
| `call`, `freq_hz` | The station, and where it was heard in hertz |
| `mode` | Mode token. Absent when unknown |
| `heard_ms` | UTC of the newest report, milliseconds since 1970 |
| `sources` | Who reported it: `suite` for an app of this station, or `cluster`, `rbn`, `pota` and others |
| `standing` | `new` for something never worked, `needed`, `dupe`, or absent. Take another word for absent |
| `note` | Why, and the park or summit, such as `new park, US-9998` |

`@fathom/waterfall` has the colors, the text and the placing of the labels, so that the apps look alike. A marker never tunes by itself.

### Signals a receiver hears

From 1.47 a receiver that hears many frequencies at once, such as `fathomsdr hunt`, says at which of those stations it hears something now: `{"type": "signals_heard", "heard": {"low_hz": 14000000, "high_hz": 14096000, "signals": [{"freq_hz": 14025000, "mode": "CW", "snr_db": 12.5}, {"freq_hz": 14030000, "mode": "CW"}]}}`. The logger can then scan only where there is a signal, while the operator's radio stays where it is. The station relays it to clients at 1.47 or later and keeps none of it.

- `freq_hz` and `mode` are those of the marker. `snr_db` is how far a signal stood above the noise in the last seconds. Without it nothing did.
- `low_hz` and `high_hz` are the range the receiver hears. A marker that is not in the list was not listened to, so nothing is known about it.
- `label` is the operator's name for the receiver, and `client` is set by the station.
- It is sent about every 2 seconds and is forgotten after 10. Each list takes the place of the one before from the same client.

It says that a signal is there and not whose it is, so it is no spot and no decoded call.

- It is no leave to send. Arming, tuning and logging stay with the operator.
- While `unassisted` is set, an app shows no spots and no calls or text that it copied from CW, and says so where they would be. Many contests count both as assistance.
- When the logger falls silent, an app keeps hiding them until the operator presses a button to show them again. A logger that crashed must not break an entry.

## Voice sending

`fathom-voice` answers `voice` message requests for the station owner. It is a client like any other: it takes the transmit lease, and the station's key guard, watchdog and passive receive apply. It runs only when the owner starts it with `--send`:

```bash
fathom-voice --devices
fathom-voice --messages DIR --output CARD --mic CARD --send
fathom-voice --messages DIR --output CARD --monitor CARD --send
fathom-voice --messages DIR --output CARD --live --send
```

`DIR/cq.wav`, or `DIR/N0CALL/cq.wav` for an operator's own, holds one channel of 16-bit sound at 8 to 48 kHz. A name has only letters, digits, `-` and `_`, so a request cannot reach another folder. From 1.48 a request can join up to 32 of them with `+`, such as `N0CALL/exchange+N0CALL/n0+N0CALL/n4` for a serial number. They go out as one message, and nothing is keyed when one is missing or all together are too long. Leave out `--mic` for messages only. An app that starts `fathom-voice` itself gives it `--until-stdin-ends` and keeps its standard input open: when the app ends, however it does, the radio is unkeyed and the program ends. `--monitor` names the operator's headphones, which play a message while it is sent. A monitor that fails does not stop the message. The operator's live voice is not played there, since it would come late.

It sends only while the radio answers and is on an amateur band in a phone mode. One message goes out at a time; a second request meanwhile is refused, not queued. It unkeys at once on a `message_stop` from the app that asked, a lease the station ends, a lost station, a failed sound card, or a change of band or mode. Nothing resumes. It never sends received sound.

From 1.13 it tells what it does with `{"type": "voice_state", "state": {...}}`, on every change and at least every 5 seconds. Without one for 15 seconds, take it as gone.

| Field | Meaning |
| --- | --- |
| `sending` | The message that goes out now. Absent for none |
| `request_id` | The request it came from |
| `vox` | `off`, `armed`, or `open` while a voice keys the radio |
| `by_hand` | It is armed for holding a key, not for speaking (1.27) |
| `takes_hand` | It can be armed that way (1.27) |
| `takes_sound` | It sends the live voice of a device (1.45) |
| `takes_parts` | One request can join several messages (1.48) |
| `microphone` | It has a microphone, so voice keying can be armed |
| `output` | The sound card that feeds the radio. Never play received sound there |
| `problem` | Why the last thing asked for did not happen, or ended early |
| `client` | The sender. The station sets it from the connection |

`{"type": "vox_arm", "arm": {...}}` arms or disarms keying by voice (VOX). Send `on` only from an explicit operator action.

| Field | Meaning |
| --- | --- |
| `on` | Arm, or disarm. Any client may disarm |
| `renew` | True to keep it armed. Send one every 5 seconds or so. A renewal never arms what was disarmed |
| `threshold_db` | Speech is louder than this, -60 to -3 dB. The default is -30 |
| `hang_ms` | How long the key stays after the last word, 100 to 3000. The default is 600 |
| `gain_db` | Gain on the microphone, -20 to 20 |
| `by_hand` | Arm for holding a key or a pedal instead of speaking (1.27). Send it only when `voice_state` has `takes_hand` |
| `talk` | With `by_hand` in a renewal: the key is held now (1.27) |
| `client` | The asking client. The station sets it from the connection |

With `by_hand`, the microphone is on the air while the key is held, however loud it is. Send a renewal with `talk` several times a second while the key is held and one without it as soon as it is let go. The sender unkeys one second after the last renewal with `talk`. Arming itself never keys. An older sender or station would take `by_hand` for keying by voice, and neither passes on `takes_hand`, so an app that waits for `takes_hand` is safe with both.

VOX goes off by itself after 15 seconds without a renewal, after a change of band or mode, when the station is lost or ends the transmission, when the lease is refused, when a sound card fails, and when one over lasts 90 seconds. A `message_stop` without a `request_id` from the app that armed it also disarms it. The microphone stays out of a recorded message.

The station relays both to clients at 1.13 or later and keys nothing for them. A value out of range gets a `fault` back to the sender. The gateway for other devices has neither.

### A live voice

From 1.45 `{"type": "voice_sound", "sound": {...}}` carries a piece of an operator's voice from a microphone that is not on the station computer. The [gateway](#devices-on-your-network) sends it for a paired device. Only a `fathom-voice` that was started with `--live` takes it, and says so with `takes_sound`.

| Field | Meaning |
| --- | --- |
| `request_id` | One for each press of the button, required |
| `n` | Counts the pieces from 0, without a gap |
| `sound` | One channel of 16-bit little-endian samples at 8 kHz, in Base64. At most half a second |
| `last` | The operator let go. Such a piece may be empty |
| `label` | Who speaks, for the owner's display |
| `client` | The asking client. The station sets it from the connection |

Piece 0 is an explicit press of the operator. It keys, or is refused, like a message request, and `message_state` tells which. The over ends with the last piece. It ends at once when no piece came for 0.7 seconds, when one is missing, when the sound comes faster than it can be spoken, after 90 seconds, and on a `message_stop`. A `request_id` that ended is never taken up again. The station keeps none of the sound. It relays the pieces to every client at 1.45 or later, so other apps should leave them alone.

## The log

From 1.46 `{"type": "log_request", "request": {"request_id": "...", "ask": {...}}}` asks the logger for its log. The [gateway](#devices-on-your-network) does so for a paired device. The station passes it to one FathomLogger at 1.46 or later and to nobody else, and the answer to the client that asked. It keeps neither.

| `ask` | Meaning |
| --- | --- |
| `{"find": {"text": "K1ABC", "most": 50}}` | The newest contacts that match, 1 to 200 of them. The text is searched as in the logger's window. An empty one matches all |
| `{"add": {"key": "...", "call": "K1ABC", "freq_hz": 14025000, "mode": "CW", ...}}` | Add a contact that the operator typed and pressed a button for. Also `sent`, `received`, `place`, `note`, and `again` when it is another contact with a station that is in the log |

`key` is the same for every try to add one contact, so a lost answer does not add it twice. The logger sets the time, the station and the operator. No field is longer than 80 characters.

`{"type": "log_answer", "answer": {...}}` has `request_id`, `lines` with the contacts, newest first (`date`, `time`, `call`, `band`, `mode`, `sent`, `received`, `place`), `more` when others match, `adds` when contacts can be added from here, `added` with `{"kind": "saved" | "dupe" | "refused", "text": "..."}`, and `problem` when there is no answer. Names, notes and grids are not in it. The logger refuses everything until its operator allows it. There is no request that corrects or deletes a contact.

## Draft requests

From 1.9 an app can ask the logger to open a contact for review with `{"type": "draft_request", "request": {...}}`. Send one only from an explicit operator action, such as a "Send to Logger" button. Hearing, decoding or selecting a station never sends one.

| Field | Meaning |
| --- | --- |
| `request_id` | Stable identity, required. A retry keeps it, so the logger opens one draft |
| `call` | The station to log, required: at most 20 letters, digits and slashes |
| `freq_hz` | Where it was heard, on the air, required |
| `mode` | ADIF mode, required, such as `CW` or `FT8` |
| `utc_ms` | UTC milliseconds when it was heard. Absent when unknown |
| `grid` | Locator the station sent. Absent when it sent none. Never looked up from the call |
| `note` | Text for the operator, such as the copy it came from, at most 200 characters |
| `exchange_sent`, `exchange_rcvd` | From 1.36. The contest exchanges, without a report, at most 40 characters each. The received one only as it was received. An older station drops both |
| `client` | The asking client. The station sets it from the connection and ignores what the sender wrote |

The station relays the request to every client that announced 1.9 or later, including the sender, and logs and tunes nothing. Older clients never receive it. A malformed request gets a `fault` back to the sender and is relayed to no one. The station keeps no queue: with no logger connected, a request is lost, so check the diagnostics report for a `fathom_logger` client at 1.9 or later before offering one.

The logger shows the draft and saves nothing until the operator does. It does not replace a contact the operator is already typing without asking.

## Lookups

From 1.32 an app can ask the logger who a station is with `{"type": "lookup_request", "request": {"request_id": "...", "call": "N0CALL"}}`. Send one only from an explicit operator action, such as a **Look up** button. `fathom_ipc::look_up` does it over a link of its own and waits for the answer.

The station passes it to one FathomLogger at 1.32 or later. The logger looks in the operator's own log and, when the operator turned them on there, asks lookup services. It answers with `{"type": "lookup_answer", "answer": {...}}`:

| Field | Meaning |
| --- | --- |
| `request_id`, `call` | Those of the request |
| `name` | First name, or how the station wants to be called |
| `place` | Town, state or both, in words |
| `grid` | Locator, as the source gave it |
| `source` | Where it comes from, in words |
| `problem` | Why there is no answer. The fields above are then absent |

Every field but the first two is absent when it was not found.

- The answer is about a person. The station gives it only to the connection that asked, keeps none of it and shows none of it. An app must not pass it on.
- Only the logger that was asked can answer, once, within a minute.
- With no such logger the station answers at once with a `problem`. A malformed request gets a `fault`.
- A plugin cannot ask, and neither can the gateway.
- An answer fills a field that the operator left empty, and does not replace what was typed. It places nothing on a map.

## Tuning requests

`set_dial` and `qsy` are answered to everybody, by a new `rig_state` or a `fault`. From 1.49 an app that has to know what became of its own request sends `{"type": "tune_request", "request": {...}}`:

| Field | Meaning |
| --- | --- |
| `request_id` | The app's own ID, at most 128 bytes. The answer repeats it |
| `freq_hz` | The dial in hertz |
| `mode` | The mode to set. Absent keeps the one of the radio, or the one it remembers for the band |
| `by_mode` | The dial for a mode, such as `{"LSB": 7030600, "USB": 7029400}`, within 10 kHz of `freq_hz`. A mode that is not there uses `freq_hz` |

The app that asked gets `{"type": "tune_answer", "answer": {...}}` with the `request_id`, and `freq_hz` and `mode` as set, or a `problem`. The others get a `rig_state` as usual. `fathom_ipc::tune_radio` asks over a link of its own and waits for the answer.

- The station reads the mode after the move, sets the dial that fits it, and sets a `mode` that was asked for again when the band brought another. After a move to another band this takes up to 2 seconds, and a key waits for it.
- A request is refused while the radio is keyed. It never keys.
- To hear a CW signal at the right pitch, give each sideband its dial. `cw_pitch_hz` in `rig_state` is the pitch of the radio's sidetone. It is absent when the radio does not tell it, and needs a radio connected through rigctld.

**Data input.** A lease holder whose audio goes into the radio's data input says so before it keys, with `{"type": "ptt_audio", "client": "...", "lease": 3, "audio": "data"}`. The station then keys with rigctld's `T 3` in place of `T 1` until the lease ends. Other connections have one transmit command and use that. `LeasePtt::with_audio` does this for an app, and an older station keys as usual. FathomDigital asks for it, and FathomModem with `--ptt-data`.

## Transmit power

From 1.33 an app can read the radio's power, or set it, with `{"type": "power_request", "request": {"request_id": "...", "percent": 25}}`. Leave `percent` out to read only. Set it only from an explicit operator action. `fathom_ipc::radio_power` does either over a link of its own and waits for the answer.

The station answers the app that asked with `{"type": "power_answer", "answer": {...}}`:

| Field | Meaning |
| --- | --- |
| `request_id` | That of the request |
| `percent` | What the radio says after the request, in percent of the most that it gives. Absent when it does not say |
| `keyed_by` | How the station keys the radio, in words for the operator. Absent when it does not key |
| `problem` | Why it was not read or set |

- `percent` is rigctld's `RFPOWER`. On many radios the most differs from band to band and mode to mode, so it is no number of watts.
- Nothing here keys. The station changes the power only on a request and does not put an earlier one back.
- It is not set while the radio transmits, while an app holds the transmitter or while the uplink is lent, and never on a station that only receives. A radio that does not tell its power is not told one.
- How the radio is keyed is chosen where the station is set up: on the panel, or with `--key-by`. An app shows it and cannot change it.
- It needs a radio connected through rigctld. Plugins and the gateway can do neither.

## Tracking lease

From 1.10 an app can borrow the receiver, the rotator or both, for one satellite pass or another short time. The operator allows each request on the [station panel](#station-panel). The lease is for receiving, unless the app asks for an [uplink](#uplink) too. Nothing in it ever keys.

1. The app sends `{"type": "tracking_request", "request": {...}}` after the operator asks it to follow something.
2. The panel shows who asks, for what and which frequencies. The operator chooses **Allow** or **Refuse** within 60 seconds.
3. The app gets `tracking_grant` with a `lease` number, or `tracking_end` with a `reason`.
4. The app sends `tracking_step` at least every 10 seconds, with a new dial, a new position, or neither.
5. The app sends `tracking_release` with its `request_id` when it is done.

| Request field | Meaning |
| --- | --- |
| `request_id` | Identity of the request, at most 64 characters |
| `target` | What is followed, such as a satellite name. The operator reads it |
| `hold_ms` | How long the lease should last, at most 30 minutes |
| `receive` | `low_hz` and `high_hz` that the receiver may use, at most 1 MHz apart. Absent leaves the radio alone |
| `rotator` | Turn the rotator |
| `uplink` | From 1.14, `low_hz` and `high_hz` that the radio may be set to transmit in, at most 1 MHz apart. It needs `receive` too |
| `client` | The asking client. The station sets it from the connection |

| Step field | Meaning |
| --- | --- |
| `lease` | Number from the grant |
| `dial` | `from_hz`, the dial this step was worked out from, `to_hz`, and `mode` when it should change |
| `point` | `azimuth_deg` and `elevation_deg`. Past 360 only when the grant's `limits` allow it |
| `uplink` | From 1.14, `from_hz`, the transmit frequency this step was worked out from, `to_hz`, `mode`, and `tone_dhz`, a CTCSS tone in tenths of a hertz |

The station reads the dial before each step. If it is more than 20 Hz from `from_hz`, the operator has turned it: the station leaves it there and sends `rig_state`, and the app goes on from the new dial. While the transmitter is keyed through the station, the dial stays where it is and the antenna goes on. The station cannot see a transmission that was keyed at the radio.

The lease ends, the antenna stops and the app gets `tracking_end` when:

- the operator chooses **Stop now**, or the time is up;
- the app disconnects, says nothing for 10 seconds, or gives the lease back;
- the radio or the rotator stops answering;
- the dial leaves the range that was allowed, or another app tunes the radio;
- the app asks for a frequency or position that was not allowed.

It never comes back by itself. The app needs a new request and a new answer. One request or lease exists at a time, and an app that connects again gets nothing back, even with the same client id.

`fathom-stationd --rotctld 127.0.0.1:4533` uses a rotctld that already runs on this computer. `--rotator-limits 0-450,0-90` sets the azimuth and elevation it may use, `0-360,0-90` by default. The station turns the rotator only under a lease or after **Turn** for a [pointing request](#pointing-requests), and sends `rotator_state` with `azimuth_deg`, `elevation_deg` and `stale` to 1.10 clients when it moves.

`--rotator PROTOCOL:PORT,BAUD` uses a controller on a serial port without a rotctld, such as `--rotator gs232b:/dev/ttyUSB1,9600`. A local bridge that carries the same bytes is named by its address, as in `gs232b:127.0.0.1:4000`. The limits, the lease and **Turn** are the same.

`--rotator pst:127.0.0.1:12000` uses PstRotator on this computer. Turn on **UDP Control** in its Setup menu. It answers on the next port, 12001, so no other program can use that one.

- It turns in whole degrees from 0 to 360. Set an overlap, or a stop in the south, in PstRotator itself.
- A turn switches off PstRotator's own tracking, and so does a stop. Turn it on again there when you want it back.
- It confirms neither. The station asks for the position after each, and says so when nothing answers.
- A rotator that reports no elevation is turned in azimuth only.

| Protocol | Controller | Turns in | Stop |
| --- | --- | --- | --- |
| `gs232a`, `gs232b` | Yaesu GS-232A and GS-232B, and the many that speak them | Whole degrees | Not answered |
| `easycomm2` | Easycomm II | Tenths | Not answered |
| `rot1prog` | SPID Rot1Prog, azimuth only | Whole degrees | Confirmed |
| `rot2prog` | SPID Rot2Prog, usually at 600 baud | The steps that the controller names | Confirmed |
| `md01` | SPID MD-01 and MD-02 set to Rot2Prog | The steps that the controller names | Confirmed |

Where a stop is not answered, watch that the antenna stands still. These were tested with simulated controllers only. Use whole degrees for the limits of a controller that turns in whole degrees, and keep a hand on its own off switch at the first try.

Without `--panel` nobody can answer, so every request is refused.

From 1.24 the station also says when the radio transmits, whoever keyed it, with `{"type": "radio_keyed", "on": true}`, and `false` when it ends or the lease does. A recorder can then leave out the operator's own voice. The station asks the radio every half second, so the news can be that late. It asks only while a tracking lease lasts, only through rigctld, and never when it is passive. A radio that does not answer is not asked again in that lease, so no news is no promise that it receives.

### Uplink

From 1.14 a request can also ask to set what the radio transmits on. The panel shows the frequencies, and the operator's **Allow** covers both. An older station ignores the field, so check its version first, and that the grant has `uplink`.

This never keys the radio. The station needs `--arm-tx`, because it asks the radio whether it transmits, and a radio connected through rigctld. It uses split on one VFO, `VFOB` unless `--uplink-vfo` names another. That VFO must not be the one that receives.

- Before the first step the station reads split, the transmit frequency, the mode and the tone. When the lease ends for any reason, it puts them back.
- Nothing is changed while the radio transmits, also when it was keyed by hand. A step that comes then is skipped. A lease that ends then is put back when the radio receives again.
- The tone belongs in every step that wants it. To set it, the station selects the uplink VFO for a moment and then the receiving one again. It does so only when the tone changes.
- `rig_state` carries `split` and `tx_freq_hz`, as the radio rounded it. Use that as the next `from_hz`. When it is more than 20 Hz away, the operator has turned the transmit dial: the station leaves it there and says where it is.
- If the radio cannot be put back within 30 seconds, every app gets a `fault` that tells the operator to check it.

## Activity

From 1.10 an app can add a line to the station's history with `{"type": "activity", "activity": {...}}`, such as a file that arrived or a recording that was made. The station relays it to 1.10 clients. From 1.30 it also shows the last 50 among the changes on its panel, with the app that sent each, until it stops. A `state` of `failed` or `problem` marks one as a problem. FathomLogger keeps the history.

| Field | Meaning |
| --- | --- |
| `event_id` | Identity, required. A later notice with the same id replaces the earlier one |
| `kind` | `transfer`, `message`, `recording`, `radio`, `upload`, `alert` or another short lowercase word |
| `state` | How it stands, such as `started`, `verified` or `stopped` |
| `text` | A short line for the operator, at most 200 characters. Never the contents of a message or file |
| `call` | The other station. Absent when there is none |
| `utc_ms` | UTC milliseconds when it happened |
| `freq_hz` | The dial, when it is known |
| `source` | Publishing app, such as `fathomdigital` |

## Decoded text

From 1.11 the station sends `{"type": "decode", "decode": {...}}` for every message a decoder program reads, with or without a callsign. Several programs can send to the station, and each keeps its own dial. A decode that names a station also comes as a `spot` with the same `event_id`, so an app that uses both can join them.

| Field | Meaning |
| --- | --- |
| `event_id` | Identity, the same as on the spot |
| `utc_ms` | UTC milliseconds when the period began |
| `program` | The program that read it, as it names itself |
| `message` | The text |
| `mode` | The mode's name. Empty when the program has not said it |
| `freq_hz`, `dial_hz` | The signal and the dial. The difference is the audio offset. Zero when the dial is not known |
| `snr` | Decibels |
| `dt_ms` | How far the signal was from its time slot |
| `call`, `to`, `grid` | Who sent it, to whom, and the locator in the text. Absent when the text has none |
| `power_dbm` | A WSPR beacon's power |
| `doubtful`, `playback`, `repeated` | Present and true when the decoder was not sure, the sound came from a recording, or the program sent an old decode again |

`{"type": "decoder_state", "state": {...}}` says what a program is doing: `program`, `dial_hz`, `mode`, `my_call`, `my_grid`, `dx_call` and `dx_grid` (the station it is set to work), `tx_enabled`, `transmitting`, `tx_message` and `period_s`. The station sends it when it changes and after the `welcome`. `closed` is true when the program left. It is a report: nothing in it tunes, keys or asks for the lease.

From 1.15 an app that decodes by itself, such as FathomDigital, sends the same two messages to the station, which passes them on to 1.11 clients. A 1.14 station ignores them.

- The station sets `program` to the name the app connected with, such as `fathomdigital`. An app that runs as a [named instance](#named-instances) may say `fathomdigital 40 m`, so that two at once are told apart.
- `event_id`, `utc_ms`, `mode` and `message` are required, and `message` is one line of at most 200 characters. A decode with a field that is not valid gets a `fault` and reaches nobody.
- The app says who sent it in `call`, `to` and `grid`. The station does not look for calls in the text of an app.
- A decode with a `call` also goes out as a `spot` from that app, with the same `event_id`, unless it is `repeated` or a `playback`.
- When the app leaves, the station tells the others that the program is `closed`.

## Filling in a decoder

From 1.12 an app can ask a decoder program to fill in a station to work with `{"type": "decoder_setup", "request": {...}}`. Send one only from an explicit operator action. Hearing or selecting a station never sends one.

| Field | Meaning |
| --- | --- |
| `request_id` | Stable identity, required |
| `program` | The program, required, as named in its `decoder_state` |
| `call` | The station to work, required: at most 20 letters, digits and slashes |
| `grid` | Its locator, four or six characters. Absent when it sent none; the program then keeps the one it had. Never looked up from the call |

The station sends that program one Configure (15) datagram, at the loopback address its own datagrams come from. It sets the call and the locator and asks for the standard messages to be made. Mode, period and audio offset stay as they are. It never sends Reply (4), or Free Text (9) with `send`, which can start a transmission. Nothing goes on the air until the operator starts it in that program.

The request gets a `fault` back, and the program hears nothing, when the program is not running, when it transmits or is set to transmit in its next turn, or when a field is not valid. There is no other answer. A program that took it says so in its next `decoder_state`, with the call in `dx_call`. One that is set to refuse requests stays silent.

The gateway for other devices has no such request.

## Which mode reads a signal

From 1.22 an app that follows a signal can say which mode reads it with `{"type": "decoder_wanted", "wanted": {...}}`, such as FathomSatellite during a pass. The station relays it to 1.22 clients and keeps nothing.

| Field | Meaning |
| --- | --- |
| `event_id` | Identity, required, the same for as long as the signal lasts |
| `mode` | The mode, required, by its lowercase name in FathomDigital's list, such as `packet-1200` or `sstv` |
| `target` | What is followed, required, at most 64 characters. The operator reads it |
| `on` | `false` when the signal is over |
| `source` | Publishing app, such as `fathomsatellite` |

Send it when the signal begins, again every 10 seconds, and once with `on` false at the end. An app that hears nothing for 30 seconds takes the signal as over, so a program that joins late or one that fails leaves nobody waiting.

It is a hint about receiving. A decoder changes its mode for it only when the operator turned that on, goes back afterwards, and leaves a mode that the operator chose meanwhile. It never tunes, keys or starts anything that transmits. The gateway for other devices does not pass it on.

## CAT health

`cat_health` says whether the radio is answering CAT. The station sends it after the `welcome` and whenever it changes:

| Field | Meaning |
| --- | --- |
| `radio` | Short radio name, such as `rigctld`, or `none` with no radio open |
| `answering` | The radio answered a poll within the last 2 s |
| `last_answer_ms` | Milliseconds since the radio last answered, or `null` if it never has |
| `stale` | The dial and mode in the last `rig_state` are more than 2 s old, or there is no radio. Do not fill a new contact from them |

The station polls every 500 ms on its own thread. A radio that stops answering is stale 2 s after its last answer, however long its CAT timeout is.

A radio that was asked for and is missing when the station starts is looked for every 5 seconds. Until it is there `radio` is `none`, tuning and keying are refused, and `radio_reason` in the [report](#diagnostics) says why. An armed station unkeys it before it uses it.

While the radio is keyed, `qsy`, `set_dial` and `set_split` are refused with a `fault`, whoever sends them. Holding the lease without keying refuses nobody.

After a `set_dial` to another band the station looks for 2 seconds whether the radio loaded that band's own mode or dial over it, and sets it again once.

## Diagnostics

A 1.1 client sends `{"type": "diagnostics_request", "client": "..."}`. The station answers that client only with `{"type": "diagnostics", "report": {...}}`. `Session::report` does both, and keeps any other event that arrives meanwhile queued.

The report holds:

- the station's API and version, its uptime, and whether it is armed;
- the watchdog limit and trip count;
- why the radio is or is not open;
- CAT health and the last dial;
- the transmit lease (holder, number, keyed);
- each connected client's id, application, version and API;
- the audio streams, and why audio is not open when that applies.

`StationReport::redacted` is the form for a support bundle. Client ids become `{application}-{n}`, audio device names are dropped, and the open reason, which can hold an address or a device path, becomes the radio name. Versions, timings and states stay. The report holds no tokens, logs or locations.

## Clock reference

From 1.8 the report can carry `clock`, the station's clock against a reference. It is absent when the station has none, which is the default, and in reports from older stations.

```json
{"source": "gps", "offset_ms": -240, "uncertainty_ms": 500, "age_ms": 800, "stale": false, "satellites": 7, "note": "NMEA time without PPS"}
```

- `source` is `gps`, `manual` or `system`.
- `offset_ms` is the reference minus the computer's clock. A positive value means the computer is behind. It is absent until the reference gives a time.
- `stale` is true when the reference has not given a valid time for 10 seconds. The last offset is kept.
- `satellites` and `note` are optional.

`fathom-stationd --gps /dev/ttyACM0[,BAUD]` reads NMEA from a receiver. The baud rate is 9600 by default.
- It uses `RMC` and `ZDA` time, but only while `GGA` reports a fix.
- Lines with a bad checksum are ignored.
- The offset is the median of the last nine sentences. Without a pulse-per-second line it is good to about half a second, which `uncertainty_ms` says.
- Latitude and longitude are not read unless `--gps-grid` is given; see [Station grid](#station-grid).
- When the receiver and the computer are a day or more apart, the note says so. Either can be wrong.
- A receiver that does not open is still reported, with the reason as its note.

`--clock-offset-ms N` reports an offset the operator measured instead.

The apps only get the offset, and nothing sets the clock by itself. The operator can press **Correct this clock** on the station panel:
- The system asks for its password (`pkexec`), then the clock moves once by the offset. Nothing repeats it. The panel lists what was done until the station stops.
- It is not offered while the network keeps the clock right, while an app holds the transmitter or follows a pass, when the reference is stale, when the two are more than a day apart, or when the difference is no larger than `uncertainty_ms`.
- Only on Linux so far. Elsewhere the panel points to the settings of the system.
- `fathom-stationd step-clock MS` is the small program behind it. It needs the rights to set the clock and does nothing else.

`--gps-delay-ms N` counts in how long after the second the receiver's times arrive, from 0 to 2000. While the network keeps the clock right, the panel tells this number. With it, `uncertainty_ms` is how far the last nine times scatter, and 100 more. The redacted report keeps the numbers and replaces the note, which can name a device path.

### Time heard by radio

`fathom-stationd --clock-audio NAME` reads the time code of WWV and WWVH in the sound of a receiver on that input, with `default` for the default one. No network and no GPS receiver is needed.
- Tune the receiver to 2.5, 5, 10, 15 or 20 MHz yourself, in AM. The station does not tune it. The sound must keep 100 Hz, so turn off low cuts and noise reduction.
- A time is given after two whole minutes that fit each other, and with every good minute after them. The offset is the median of the last nine.
- `uncertainty_ms` is 200 more than those scatter. The way from the transmitter, the receiver and the sound card make the time late by some part of that, and it is not counted in.
- `stale` is true after 15 minutes without a minute read, because signals fade.
- `source` is `system`, so that an app from before 1.31 can still read the report, and `broadcast` is `"WWV or WWVH"`. Both send the same code.
- **Correct this clock** works with it as with a GPS receiver.

The code is described in [NIST Special Publication 432](https://nvlpubs.nist.gov/nistpubs/Legacy/SP/nistspecialpublication432e2002.pdf), 2002 edition, chapter 3.

## Station grid

With `--gps DEVICE --gps-grid` the station tells the apps on this computer which six-character grid square it is in, an area of about 5 by 9 km. It is off by default. From 1.18 an app gets this after the welcome and on each change:

```json
{"type": "station_grid", "grid": "FN31pr", "fixed": true}
```

- `fixed` is false when the receiver has lost its position. `grid` is then the last square that was known.
- The position comes from the `GGA` sentence, only while the receiver has a real fix. An estimate, a position that was typed in and a simulator do not count.
- Another square counts after ten seconds in it, at least 50 m past the edge, so the noise at an edge does not switch back and forth.
- The coordinates stay inside the station. The diagnostics report, the gateway and the log file hold neither them nor the grid.
- **Show position** on the station panel shows the latitude, longitude, altitude and square of the receiver, with or without `--gps-grid`. It is hidden again whenever the page is opened. The page asks for it apart from the report, and a website or a device on the network cannot. Another program on this computer could pretend to be the page, as it could read the receiver itself.

An app must say where its grid comes from, let the operator use another one, and not send it to anyone without the operator's consent.

## Station identity

The operator can write a callsign, a grid square, the height above sea level, the units and a theme once, under **Your station** on the [station panel](#station-panel). It is kept in `station.json` beside the saved setups, and every station of this computer reads the same file. From 1.28 an app gets this after the welcome when something is kept, and on each change:

```json
{"type": "station_identity", "identity": {"call": "N0CALL", "grid": "FN31pr", "height_m": 120.0}}
```

- An empty text, or no `height_m`, was not given. An identity with nothing in it takes back what was said.
- The callsign has capital letters. The grid has four or six characters.
- From 1.43 there can also be `units`, `metric` or `imperial`, and `theme`, a name of `@fathom/theme` such as `night`. Both are empty when each app keeps its own. An app that does not know the theme keeps its own.
- An app offers it, for example at the first start. It does not overwrite what the operator chose in the app, and says where a value comes from. Without the station the app goes on with its own values.
- A [grid from a GPS receiver](#station-grid) is newer than the one written here. An app that uses the receiver goes back to its own or this one when the fix is lost.
- The report, the gateway and the log file do not hold it. The page asks for it apart from the report. An app does not send it to anyone without the operator's consent.

An app that only wants to know it once asks with `fathom_ipc::identity_of`. `StationOffer` of `@fathom/ui` shows the offer with one button.

## Sample client

`station-watch` is a read-only client. It prints the station's API and report, then rig state and CAT health as they change. It never asks for the lease and never tunes.

```bash
cargo run -p fathom-client --example station-watch -- --station 127.0.0.1:7311 --seconds 30
cargo run -p fathom-client --example station-watch -- --export          # redacted JSON
cargo run -p fathom-client --example station-watch -- --export --full   # everything
```

## Station panel

`fathom-stationd --panel` serves a page at `http://127.0.0.1:7310/` for a browser on the same computer. `--panel ADDR` picks another loopback address. It is off unless asked for, and the station does not start if the address is taken or not loopback.

The page shows the [diagnostics](#versions) report once a second: the radio and whether it answers, the transmit state, audio, the clock reference, and the connected apps with their versions. Values are marked when the radio, the station's own loop or the station itself stops answering. When an app asks for a [tracking lease](#tracking-lease), the page shows the request with **Allow** and **Refuse**, and **Stop now** while it lasts. A [pointing request](#pointing-requests) shows **Turn** and **Ignore**, and **Stop** while the antenna turns. 

**Stop transmitting** ends the transmit lease at once, whichever app holds it, and refuses every new one until the operator presses **Let apps transmit again**. That button never keys: the operator has to send again from the app. The button is there only on a station that may transmit. The app hears `ptt_released` with the reason `shutdown`, and a refused request names the operator. The stop is not kept when the station restarts, and neither is any lease.

From 1.38 an app can ask for the same with `{"type": "station_stop", "by": "Phone"}`, where `by` may be empty and names whoever wished it. It also stops a turning antenna and ends a tracking lease, and the station relays it to 1.38 clients with the sender's `client`, so that an app ends its own scanning or its queue. A plugin may not send it. No message takes it back. A station without a panel stays stopped until it is started again.

With [several radios](#several-radios) the page lists them all. It can change their order, take one that does not run off the list, pause or resume following another dial, and take the operator's word that a radio does not transmit.

Nothing else on the page changes the station.

| Path | Answer |
| --- | --- |
| `/status.json` | `{"age_ms": 120, "report": {...}}`. `age_ms` is the age of the report, which grows if the station's loop stops |
| `POST /tracking` | Takes the operator's answer: `{"do": "allow", "lease": 3}`, or `refuse` or `stop`. The browser must say that it comes from this page |
| `POST /point` | Takes `{"do": "turn", "id": 4}`, or `ignore` or `stop`, from this page only |
| `POST /transmit` | Takes `{"do": "stop"}` or `{"do": "allow"}`, from this page only |
| `POST /radios` | Takes `{"do": "up", "name": "Second"}`, or `down`, `forget` or `clear`, from this page only. `409` says why not |
| `POST /follow` | Takes `{"do": "follow"}` or `{"do": "pause"}`, from this page only |
| `/report.json` | The redacted report for a support request, without device names, addresses or client ids |

The listener answers only a `Host` of `localhost` or its own address, with its port, so a website that points its name at this computer is refused. Apart from the answers it takes `GET` and `HEAD` only, and it sends no cross-origin headers. Any program on this computer can read it. Other devices cannot. They use the gateway.

From 1.16 an app may send `app_health` when its records change: contacts that wait to be sent (`uploads`), the log it shares with other computers (`shared_log`) and its `backup`. Each item has how many wait, how many need the operator, when it last worked and what is wrong. The panel shows them, and a backup older than a week stands out. The station passes them to no other app. An empty list takes back the last one.

From 1.21 the page also lists each decoder program with its dial, its mode, whether it transmits and when it last read a message, and marks one that was not heard for 30 seconds. **What happened** shows the last 100 changes with their time in UTC: apps, decoders and the radio coming and going, the transmitter given and taken back, the time limit, the operator's own stops, and failures of audio, clock or copies. An app that only opens a second connection to transmit is not told as a new one. Something that comes and goes within half a second may be missed. The page can show only the problems, and can keep the list in view while the rest scrolls. A problem that comes up while the page is open, such as a radio that stops answering, is shown over the page until **Got it** is pressed or it is over. The list is not kept when the station stops, and the report for support has it without names.

### Saved setups

Options can be saved under a name, so a radio, its sound card and its antenna are typed once:

```
fathom-stationd setup save Shack --rigctld 127.0.0.1:4532 --audio-input "USB Audio" --antenna "40 m dipole" --panel
fathom-stationd --setup Shack
fathom-stationd setup list
fathom-stationd setup remove Shack
```

A setup is checked before it is saved, and saving the same name replaces it. It never holds `--arm-tx`, so transmitting is allowed anew at each start. `--name`, `--antenna` and `--amplifier` are only shown on the panel; the station does not switch either one. Setups are in `setups.json` in the user's Fathom data folder, or in the file given with `--setups FILE`.

The panel starts a saved setup as another station with a press on **Start**. That one receives only, runs without a window, and goes on when the first one ends. Give the setup its own `--radio`, `--listen` and `--panel`, so that the panel shows it and links to it. What it writes is in `station-NAME.log` beside `setups.json`. A setup file that was changed by hand to hold `--arm-tx` or `--tx-together` is not started this way. **Stop this station** on a panel unkeys the radio and ends that station.

## Several radios

Each radio has a station process of its own, so one that fails takes no other with it. Give each a name, its own addresses and its own radio:

```
fathom-stationd --radio Main --rigctld 127.0.0.1:4532 --panel --arm-tx
fathom-stationd --radio Second --rigctld 127.0.0.1:4534 --listen 127.0.0.1:7331 --panel 127.0.0.1:7330 --arm-tx --follow Main
```

An app reaches a radio through the `--listen` address of its station. `fathom_ipc::ChosenRadio` keeps the operator's choice in a file of the app and gives the address to connect to. It asks the station for its name first, so an app never talks to another radio that took over the address, and it finds a chosen radio whose station moved. Every panel lists all the radios: what each one does, its dial, and a link to its panel. `fathom-stationd radios list` prints the same. Up to eight are remembered.

**Only one transmits at a time.** A station asks for every key, and the first one gets it. The other app hears a `fault` that names the radio in the way, and the panel notes it. A station with `--arm-tx` always takes part, as `Radio` or under its `--name` when it has no `--radio`, so that none transmits without the others knowing.

With `--tx-together` on both, two radios may transmit at once when

- they are in different amateur bands, and both dials are known;
- they have no `--shares NAME` in common, such as an antenna or an amplifier.

A radio that transmits beside another one is not tuned to another band by an app. When somebody turns its knob into the band of the other one, the one that moved stops and its lease ends. The station reads the dial every half second, so that can take most of a second. `--tx-together` is not saved in a setup.

**A station that is lost while it transmits blocks the others.** Nobody knows then whether its radio still does. The others may transmit again when

- that station starts again with `--arm-tx` and its radio accepts the unkey; or
- the operator looks at the radio and presses **I looked: it does not transmit** on a panel, or runs `fathom-stationd radios clear NAME`.

The same goes for a radio whose file cannot be read. When the folder cannot be written, nothing is keyed.

**Linked dials.** `--follow NAME` sets this radio to the dial and mode of that one. It never keys. It waits while this radio transmits or an app holds its transmitter, and stops as soon as this radio is tuned by itself, until **Follow** is pressed on its panel. A radio that follows cannot be followed.

A station does not start under a name that is in use, or with a radio control address, serial port or rotator that the station of another radio uses. `--rigctld-port N` gives a second `--manage-rigctld` its own port.

**What this cannot do.** It knows of keys that apps ask a station for on this computer, by this user. A microphone, a foot switch, a straight key, a program that keys by itself and a station on another computer without [a cable to this one](#interlocks) go past it. It does not see a split that was set on the radio itself. Two transmitters near each other can damage a receiver or an amplifier: use a hardware interlock and band filters as well.

From 1.25 the diagnostics report has `radios`, one for each: `name`, `this` for the radio of the station that reports, `state` (`off`, `quiet`, `receives`, `transmits` or `unsure`), the dial and mode, `armed`, `together`, `shares`, `follows`, `paused` with the reason, `decoders`, `decoded_ms`, and the loopback addresses `station` and `panel`. The report for support leaves out names and addresses. The files are in `radios` in the user's Fathom data folder, or in `--radios-dir DIR`; another program should read the report and not the files.

## Interlocks

A station with `--arm-tx` can be wired to things that must say yes before it keys. Each wire is a serial port, such as a USB adapter, with nothing else on it. The control lines are used and no data is sent.

```
fathom-stationd --rigctld 127.0.0.1:4532 --arm-tx --panel --interlock Amplifier=CTS:/dev/ttyUSB1
fathom-stationd --rigctld 127.0.0.1:4532 --arm-tx --panel --other-computer Laptop=/dev/ttyUSB1
```

**A contact.** `--interlock` names an input line, `CTS`, `DSR` or `DCD`. The amplifier, antenna switch or relay raises it while it is ready. For a bare contact the station holds RTS up beside CTS, and DTR up beside DSR and DCD, so the contact goes between the two. The station looks before every key and ten times a second during one. When the line drops it unkeys, the turn of the app ends, and nothing is sent again by itself.

**Another computer.** Two stations that share an antenna or an amplifier are joined by a null modem cable, which crosses RTS and CTS. Give both `--other-computer`. Only one transmits at a time, on any band. Each holds its line up only while its radio does not transmit, and it raises the line only after the radio accepted an unkey. To key, a station takes its line down, waits 60 ms and looks at the other one again, so every key starts that much later. When both ask in the same instant, both may be refused: try again. The two need no network.

**No answer means no.** A cable that was pulled, a computer that is off, a station that ended or receives only and a port that cannot be read all keep the radio from being keyed. Start the station without the option to work alone. After an adapter was pulled, start the station again.

**What this cannot do.** It takes up to a fifth of a second to unkey, so it does not replace the protection inside an amplifier. It does not notice a contact that is stuck closed. A foot switch or a program that keys by itself goes past it. Some adapters hold their lines when a program ends or the computer crashes: end the station once with a meter on the line, or look at the other panel, before you rely on it. Try it with a dummy load first.

The app hears a `fault` that says what is in the way, and the panel lists every wire. From 1.34 the diagnostics report has `interlocks`, each with `name`, `ready` and, when it is not, `why`. The report for support leaves out the names. Setups can hold both options.

## The second dial

`--second-vfo VFOB` (or `VFOA`, `Main`, `Sub`) also reads the other dial of the radio, such as VFO B or a sub receiver. The panel shows it and can swap the two. It is off unless named.

rigctld works on the VFO that is selected. To read the other one the station selects it, and on some radios that moves the transmitter too. Therefore

- it asks the radio first whether it transmits, and leaves it alone then. Only an armed station may ask, so this needs `--arm-tx`. Keying from an app waits until the first VFO is selected again, which takes a few commands;
- it does not look while an app holds the transmitter or a tracking lease. Otherwise it looks every three seconds, and `age_ms` says how old the reading is;
- it selects the first VFO again whatever happened. If the radio refuses that, the station neither tunes nor keys until it worked.

A station that is killed in the middle of a look leaves the other VFO selected. Look at the radio after such an end. A hand key pressed in the middle of a look can go out on the other VFO on a radio that couples them. Do not use this option with such a radio while you key by hand.

`FathomRig` profiles that can read VFO B without selecting it do so in passive receive as well.

From 1.26 an app sends `{"type": "set_second", "freq_hz": 7030000, "mode": "CW"}` to move it, with `mode` null to leave the mode, and `{"type": "swap_dials"}` to exchange the two. Swapping uses the radio's own command, `XCHG`, and the station checks that the dials moved. A `fault` says why not. The diagnostics report has `second` with `vfo`, `freq_hz`, `mode`, `selected` when the operator selected it on the radio, `age_ms` and `problem`. Plugins cannot do either.

## Tuning from the panel

The **Radio** part of the [station panel](#station-panel) turns the dial while an app is closed or on another screen. Choose a digit of the frequency, then press − or +, turn the wheel over it, or use the arrow keys. **Go to** takes megahertz (`14.025`) or the dial as it is shown (`14.025.300`). **Band** goes back to where the radio last was on that band while the page was open, or to the lower edge. **Mode** sets a mode by its Hamlib name.

It follows the rules of the kept frequencies: it is refused while an app holds the transmitter or another radio needs the band, it ends a scan, and it pauses a dial that follows another radio.

### Settings for each radio

These options belong to one radio. Save them with the rest in a [setup](#saved-setups), so each radio keeps its own.

| Option | What it does |
| --- | --- |
| `--data-mode PKTUSB,80=PKTLSB` | What `DATA` means on this radio, and on the bands that need another mode. `PKTUSB` unless set. The mode can also be `PKTLSB`, `USB`, `LSB`, `RTTY` or `RTTYR` |
| `--baud 19200`, `--civ-address 94` | The speed of the port, and the address of an Icom radio |
| `--line stop=2,handshake=None,rts=OFF,dtr=OFF` | The serial port: `data`, `stop`, `parity`, `handshake`, `rts` and `dtr`. What is not named stays as Hamlib has it. `rts=Unset` and `dtr=Unset` leave the line as the port opens it |
| `--hamlib-set post_write_delay=5,retry=3` | Other settings of Hamlib for this model, by the names that `rigctl -m MODEL -L` lists |
| `--key-by RTS` | How the radio is keyed: `CAT`, `RTS` or `DTR`, or `RTS:/dev/ttyUSB1` for a port of its own. Also `CM108:/dev/hidraw0` for a USB sound device with a transmit pin, `GPIO:17` for a pin of a small computer, `GPION:17` for one that is low to key, and `PARALLEL:/dev/parport0`. Hamlib's way for the model unless set |

The panel and the apps can ask for the mode `DATA`. The station then sends the radio its own mode and reports that one.

`--line`, `--key-by` and `--hamlib-set` need `--manage-rigctld`, because the program that opens the port sets it up. `--hamlib-set` refuses a setting that has an option of its own, and any that names a file, a port or a network address. A line that keys the radio cannot have other work on the same port. `--key-by` does not allow transmitting: that still needs `--arm-tx`. There is no VOX: a radio that keys itself on sound cannot be stopped by the station.

### Choose the radio on the panel

**Choose the radio…** under **Radio** on the [station panel](#station-panel) does the same without options. It lists the radio models of the installed Hamlib and the serial ports, with the settings above. On Linux the lasting names from `/dev/serial/by-id` come first. It can also use a `rigctld` or an XML-RPC server that already runs on this computer, or send Kenwood commands through a serial port without Hamlib. These are `--rigctld`, `--cat xmlrpc:127.0.0.1:12345` and `--cat kenwood:/dev/ttyUSB0,38400` as options. **Test connection** reads the dial and the mode, and never keys the radio.

An XML-RPC server has the mode names of the maker of the radio, such as `CW-R` or `USB-D`. The station reports `CWR` and `PKTUSB` for them, and sends the server its own name. A mode that the radio does not have is refused before the dial moves.

A radio, a `rigctld` or an XML-RPC server is used only through this computer, and the `rigctld` that the station starts listens only on it. Other devices reach the station through the [gateway](#devices-on-your-network).

**Save and start again** keeps the choice as a [setup](#saved-setups) with the other options that the station has now. The station then releases the transmitter, stops, and starts again at the same address with that setup. It starts **receive only**, also when it was started with `--arm-tx`. When it cannot start, such as when another station has that radio, it goes on as it was and says why. The panel cannot choose a program, a file or another computer's `rigctld`, and how the radio is keyed stays an option.

### A rigctld with a password

Hamlib 4.5 and newer can start `rigctld` with a password (`-A`). Give it on the panel, or put it in the first line of a file and add `--rigctld-password-file FILE` to `--rigctld`. The panel keeps it in a file of its own beside the setups that only you can read. It is sent only to that `rigctld`, and only after it refused a command without it. It is in no report and in no message. Hamlib sends it over the connection as an MD5 digest, which protects little, so `rigctld` must still be on this computer.

## More of the radio

For a radio connected through `rigctld`, the [station panel](#station-panel) also shows:

- **Signal**: the radio's meter in S units, as Hamlib gives it. It is read only while the page is open or the station steps through frequencies, and not while an app holds the transmitter.
- **Clarifier** (RIT): how far the receiver is off the dial, up to 9999 Hz. The buttons move it; **Reset** sets it to zero. It never moves the transmitter.
- **Antenna**: the sockets that you named with `--antennas "1=Vertical,2=Beam"`. One press switches. The station refuses that while an app holds the transmitter or the radio says that it transmits. A receive only station never asks the radio whether it transmits, so do not switch there while you transmit by hand.

What the radio refuses three times is not shown and not asked for again until the link has been away.

`extras` in the diagnostics report (1.29) has `signal_db` in decibels over S9, `rit_hz`, `antenna` and `antennas`. Each is left out when the radio does not have it, and the whole of it when nothing was read for five seconds. A redacted report leaves out the antenna names. Apps cannot set any of them.

### Starting the apps

**Connected apps** has a button for each desktop app that is installed on this computer: FathomLogger, FathomCW and FathomDigital. An app that already runs shows its window. The station looks where the installers put them. For another place, such as an AppImage, start it with `--app logger=/home/op/FathomLogger.AppImage`; the names are `logger`, `cw` and `digital`. The page can only name one of the three. It cannot send a program or an option.

An app that was started here goes on when the station stops.

### Meters

For a radio connected through `rigctld`, the panel also shows the transmit power in watts and the SWR while the station transmits, and the supply voltage and the temperature of the radio at any time. A meter that the radio does not have is not shown. An SWR of zero is a radio that did not measure, and is left out.

From 1.40 the diagnostics report has `meters` with `swr_hundredths` (150 is 1.5), `power_w`, `supply_mv` and `temperature_c`, each only when it was read in the last three seconds.

### Band scope

The panel can show the band scope of an Icom radio on native CAT: `ic-705`, `ic-7300`, `ic-7300mk2`, `ic-7610`, `ic-7760`, `ic-7850` and `ic-9700`. It is off unless the station starts with `--scope`:

```sh
fathom-stationd --native ic-7300 --device /dev/ttyUSB0 --baud 115200 --scope
```

In the radio's menu, set **CI-V USB Port** to **Unlink from [REMOTE]** and **CI-V USB Baud Rate** to **115200**. The station refuses a slower serial port. An IC-705, IC-7610, IC-7850 or IC-9700 can send it [over your network](fathomrig.md#an-icom-radio-on-your-network) instead, without these settings. When the radio sends nothing for five seconds, the panel names these two settings. Everything else goes on without the scope.

- The scope is read only while the panel is open. The station switches the radio's scope on when it is off. When nobody looks, or the station stops, it ends the data and switches the scope off again when it was off. A station that is killed cannot do that.
- The picture has the edges that the radio is set to, and the line marks the dial. A click tunes there, to the nearest 100 Hz. The heights are the radio's own and are not calibrated.
- **Width of the scope** sets how much is shown, from 5 kHz to 1 MHz with the dial in the middle. A radio that showed fixed edges changes to that. The radio keeps the width after the station stops.
- On a radio with two receivers it is the scope of the main one.
- The picture is for the panel only. It is not in the diagnostics report and apps do not get it.

`check-native` with `--scope` reads one line, prints its edges and leaves the scope as it was.

### What the radio can do

The station asks `rigctld` once for its lists of meters, settings, switches and modes, and does not ask for a meter that the radio lacks. The panel shows them under **What this radio can do**. From 1.41 `extras.can` in the diagnostics report has them as `tells`, `sets`, `switches` and `modes`, in Hamlib's words, such as `SWR`, `RFPOWER` and `TUNER`. They come from Hamlib's description of the model, so a radio with an option missing may do less.

### Amplifier and tuner

With `--ampctld 127.0.0.1:4531` the station uses an `ampctld` of Hamlib that already runs on this computer. The panel then has an **Amplifier** section with its state, power, SWR and what it says is wrong, and **Operate** and **Standby**.

- The station tells the amplifier where the radio is when the band changes or the dial moved by 5 kHz. An amplifier with a tuner of its own can follow with it.
- While it operates on another band than the radio, a key waits for up to a second and a half and is then refused. An amplifier that refuses three times to be told is left to the operator, and the panel says so. One that does not answer does not keep the station from transmitting, because nobody can tell what it does. Use an [interlock](#interlocks) for one that must.
- **Operate** is only for the operator at the panel. It is refused while the radio transmits, while transmitting is stopped and on a station that only receives. **Standby** always works. The station never switches the mains of the amplifier and never resets a fault.
- Two stations cannot use one amplifier.

**Antenna tuner of the radio** appears when `rigctld` lists the switch `TUNER`. It puts the tuner in the line or takes it out, and is not the command to tune. Some radios may tune by themselves with a tuner in the line. For that reason no rule can switch it, and a station that only receives, or where transmitting is stopped, does not switch it in.

From 1.42 the diagnostics report has `amplifier` with `state` (`off`, `on`, `standby`, `operate`, `unknown`, or empty while it does not answer), `power_w`, `swr_hundredths`, `fault` and `problem`, and `extras.tuner`.

### Finding the radio

**Choose the radio** lists under **Found on USB** each radio that says its model in the name of its port. On Linux many radios with a USB socket do. On other systems, and behind a separate adapter, the operator chooses the model and the port from the lists.

**Try it** starts `rigctld` with that model and port beside the running station, asks for the frequency and the mode, and stops it. It does so with each speed until the radio answers. The operator compares the frequency with the radio, because models of one maker often answer alike. Nothing is saved or set, and nothing asks the radio to transmit. A port that this station or another one uses is refused. Opening a serial port can raise its RTS and DTR lines, which key some interfaces, so nothing is opened before **Try it** is pressed.

### Rules

**Rules** on the panel choose the antenna and the power by band and mode, and stop transmitting when a meter goes too far. A rule can never transmit, turn a rotator or tune. There is no way to write one that does.

**The radio comes to a band or a mode.** The rule then chooses one of the antennas named with `--antennas`, sets the power in percent, or stops transmitting, such as on a band without an antenna. The rules are asked from the top. The first one that fits and names an antenna chooses the antenna, and the same goes for the power. A rule acts when the band changes or another rule becomes the first that fits. When you choose another antenna by hand it stays until then.

A key waits until the rules have looked at the new dial, for up to a second and a half. When the antenna that a rule wants cannot be chosen, **every key is refused** and the panel and the app hear why. The station tries again every two seconds. Turn the rule off to transmit without it. A power that cannot be set is only shown beside the rule.

**A meter goes past a limit.** SWR and power are looked at four times a second while the station transmits, the supply and the temperature once a second. Two readings in a row past the limit count. The rule then only tells you, or it unkeys, ends the turn of the app and refuses every key until you press **Let apps transmit again**. `rule_stopped` and `rule_done` are in the events of the report from 1.40, without their text in the report for support.

**What this cannot do.** It takes a second or more after the SWR rose, and longer with a slow serial line, so it does not replace the protection inside the radio or an amplifier. It sees keys that apps ask the station for, not a microphone, a hand key or a foot switch. When you turn the dial by hand, the station notices up to half a second later. A radio that does not tell a meter is not watched, and the panel says so beside the rule. Rules need a radio connected through `rigctld`.

They are kept in `rules.json` beside the saved setups, one file for each `--radio` name. A station with a file that cannot be read does not start, because it would transmit without its limits.

### Kept frequencies

Every station of this computer shows the same **Kept frequencies**, up to 200, from `memories.json` beside the saved setups. They are not written into the radio. **Keep it** stores where the radio is now with its mode, over an earlier one of the same name. **Tune to** goes back to one, unless the transmitter is in use.

**Step through them** tunes to each in turn, for 2 to 30 seconds. It can wait where the meter shows a signal over a chosen strength, and goes on three seconds after the signal has gone. It only receives. It ends when you turn the dial, when an app tunes the radio, asks for the transmitter or follows a satellite, and when the radio does not go where it was sent. It never starts again by itself.

## Named instances

A desktop app of the suite can run several times at once, each with settings, logs, media and a window of its own:

```sh
fathomdigital-desktop --instance "40 m"
```

- The name has 1 to 24 letters, digits, spaces, `-` or `_`. Without one the app is what it always was.
- Each has a folder of its own below `instances` in the app's data folder, and its name in the title of the window and at the station.
- Starting an instance that runs already shows its window. Nothing opens twice on the same files.
- The station still gives the transmitter to one at a time.

The shared code is `fathom-instance`. The README of an app says whether it can do this.

## Devices on your network

`fathom-stationd --gateway 192.168.1.20:7320` lets a phone or another computer see the dial, and tune when you allow that device. Use a private address this computer has. It is off unless asked for, and a public address is refused. A new device can only view and [stop the station](#stop-from-a-device). To watch from elsewhere, see [your own private network](private-network.md). The [design](gateway-design.md) explains the rules.

1. Run `fathom-stationd gateway-link` on the station computer and open the link it prints. It opens the controls at `127.0.0.1:7321` and works once. Each use makes a new one.
2. Choose **Show a code**, and scan the QR or type the address and code on the device.
3. The device warns about the certificate. Compare its SHA-256 fingerprint with the one on the controls before you accept it. If they differ, stop.
4. Accept the device on the controls. It can view.
5. Tick **May tune** to let it set the dial and mode. Its operator also has to turn tuning on, and again whenever the device has been silent for 5 seconds.
6. To let a device hear a receiver and see its waterfall, start the station with `--gateway-receive 127.0.0.1:7312` as well, and tick **May listen**. The address is that of a [receive stream](receive-streams.md) on this computer, such as the one of FathomSDR.

**May use the antenna** is there when the station has a rotator (`--rotctld` or `--rotator`) or named sockets (`--antennas`). The device then sees where the antenna points, turns it to a bearing with one press, stops it, and chooses a socket. The limits, the 3 minutes and the refusals are those of the [station panel](#station-panel): one turn at a time, none while an app has the rotator, and no other socket while the radio transmits. A turn goes on when the device goes away.

**Operators** are for a station with several people. Add each by name, tick what they may do, and say who uses a device. A device can then do only what is ticked for both, and its page and the history name the person. A new operator can only view, and so can the devices of one you remove, until you give them to somebody else.

**May transmit** lets a device ask the apps of the station computer to transmit a text: FathomCW for CW, FathomDigital for a digital mode, `fathom-voice` for a recorded message. All of these have to hold:

- The station runs with `--arm-tx`, and the app that sends runs and is armed there. `fathom-voice` has no arming of its own: it plays what is asked for while it runs.
- You ticked **May transmit**, and for the operator of the device, too.
- **Allow transmitting** was pressed on the device. Only one device may transmit at a time. It ends when the device is not heard for 3 seconds or sends nothing for 10 minutes.
- The radio does not transmit, and the text before is over.

What goes out is stopped when the device is not heard for 3 seconds, when it is disarmed or loses the permission, and by **Stop this message**. Nothing is sent again by itself. When no app takes a text within 4 seconds it is called back, so that it cannot go out later. The device also shows the last 30 texts that the apps read off the air. Allow it only to someone who may operate your station.

**May use the log** shows the newest contacts of FathomLogger on the device, finds one, and can add a contact. FathomLogger has to be open, and its operator turns this on there, too: **Settings**, **TV or second screen…**, **On the station's page**. The frequency and the mode follow the radio until they are typed. Correct and delete contacts in FathomLogger.

**Talking.** When `fathom-voice` runs with `--live`, the device also has **Use this device's microphone** and then **Hold to talk**. The radio transmits while the button is held. It stops when the button is let go, the page is left, the connection is lost or too slow, or after 90 seconds. It never goes on by itself: press again. The voice reaches the radio a little late, mostly under a second, so give the other station a moment. Try it into a dummy load first, and set the radio's drive as for a recorded message.

### Stop from a device

Every accepted device has **Stop the station**. One press ends a transmission, a turning antenna and tracking at once, whichever app is behind them. After that no app can transmit until **Let apps transmit again** is pressed on the [station panel](#station-panel), or until the station starts again when it has no panel. Nothing on the network can take a stop back, so think of that when nobody is at the station.

A device that may tune also sets the width of the receive filter, when the radio tells its own. That is so with `rigctld` for most radios, and not with a radio the station reads by itself.

A shared password lets people watch without a code. It is off until you set one, and it never allows tuning, listening, sending or stopping. Viewers see the frequency, mode, split and whether the radio transmits. Your callsign is shown only if you type one in the controls.

`--gateway-dir DIR` chooses where devices and the key are kept, and `gateway-link` takes the same option. The default is `fathom/gateway` in your data folder. `--gateway-controls ADDR` moves the controls to another loopback address. If the address goes away, the gateway closes and stays closed until you turn it on in the controls. The station carries on without it.
