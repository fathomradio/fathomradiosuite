# Station API

`fathom-stationd` listens on `127.0.0.1:7311`. Each message is a `FIPC` frame: the four bytes `FIPC`, frame version `1`, a flags byte, a big-endian `u32` length, and a JSON object whose `type` names the event in snake case. `fathom-ipc` reads and writes these frames, and `fathom-client` is the application side.

## Versions

The station and each client announce an API version, `major.minor`. The current version is `1.1`.

- The client's `hello` and the station's `welcome` carry `"api": {"major": 1, "minor": 1}`. A 1.0 peer leaves the field out, and a peer that receives no version treats the other side as 1.0. Older peers ignore the field.
- Peers with the same major version talk. A station turns away a client of another major version with a `fault` that names both versions, and closes the connection. A client given a `welcome` from another major version returns a standalone link with the same reason.
- A minor version only adds events and fields. The station sends a 1.1 event only to clients that announced 1.1 or later, so a 1.0 client never sees one.
- `fathom-ipc` skips an event whose `type` it does not know, rather than failing the read. `SuiteEvent` is `#[non_exhaustive]`, so a `match` on it needs a wildcard arm.

| Version | Adds |
| --- | --- |
| 1.0 | `hello`, `welcome`, `bye`, rig state, claims, dial and split, the PTT lease, spots, QSOs, audio, faults |
| 1.1 | `api` in `hello` and `welcome`; `cat_health`; `diagnostics_request` and `diagnostics` |

When an app moves its pin to a foundation commit with 1.1, two kinds of code change: a `SuiteEvent::Hello` or `SuiteEvent::Welcome` built in the app's own code (usually a test fake) needs `api: None`, and an exhaustive `match` on `SuiteEvent` needs a wildcard arm.

## CAT health

`cat_health` says whether the radio is answering CAT. The station sends it after the `welcome` and whenever it changes:

| Field | Meaning |
| --- | --- |
| `radio` | Short radio name, such as `rigctld`, or `none` with no radio open |
| `answering` | The radio answered a poll within the last 2 s |
| `last_answer_ms` | Milliseconds since the radio last answered, or `null` if it never has |
| `stale` | The dial and mode in the last `rig_state` are more than 2 s old, or there is no radio. Do not fill a new contact from them |

The station polls every 500 ms on its own thread. A radio that stops answering is stale 2 s after its last answer, however long its CAT timeout is.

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

## Sample client

`station-watch` is a read-only client. It prints the station's API and report, then rig state and CAT health as they change. It never asks for the lease and never tunes.

```bash
cargo run -p fathom-client --example station-watch -- --station 127.0.0.1:7311 --seconds 30
cargo run -p fathom-client --example station-watch -- --export          # redacted JSON
cargo run -p fathom-client --example station-watch -- --export --full   # everything
```
