# Plugins

A plugin is a program of its own that talks to `fathom-stationd` on the same computer. It can be written in any language that opens a TCP connection and reads JSON. It is not loaded into the station, so a plugin that crashes takes nothing with it.

This guide is for station API **1.23**, the first version that knows plugins. [Station API](station-api.md) describes every event.

## Try the sample

[`examples/plugin`](../examples/plugin) has a sample in Python 3 that needs nothing else.

```bash
cargo run -p fathom-stationd            # or the station you already run
python3 examples/plugin/dial_note.py --place FN31 "Club station"
```

It prints the dial and the mode when they change, and puts a point on the map of each connected app that has one. `fathom_plugin.py` beside it is the connection. Copy it next to your own program. In Rust, `fathom-client` does the same with `SuitePeer::Plugin`.

## The connection

1. Connect to `127.0.0.1:7311`. The operator may have chosen another port, so let them set it.
2. Send `hello` with the peer name `plugin`, a name of your own in `client`, your version, and the API you were written for:

   ```json
   {"type": "hello", "peer": "plugin", "client": "dial-note", "version": "0.1.0", "api": {"major": 1, "minor": 23}}
   ```

3. Read `welcome`. It carries the station's API version. Then `rig_state` follows, and more events as things change.
4. Send `bye` before you close.

Each message is a frame: the bytes `FIPC`, then `1`, then `0`, then the length of the JSON as four bytes with the highest first, then the JSON in UTF-8. A frame holds at most 262,144 bytes of JSON. A frame can arrive in pieces, and several can arrive at once.

## What a plugin may send

| Event | What comes of it |
| --- | --- |
| `spot`, `decode`, `decoder_state` | Shown by the apps like other signals |
| `map_observation` | A point, a path or an area on the map |
| `activity` | A line in the logger's history, when the operator keeps one |
| `draft_request` | The logger opens a contact for the operator to check and save |
| `point_request` | The station's panel offers a bearing. The antenna turns only after the operator presses **Turn** |
| `app_health` | How the plugin does, shown on the station's panel |
| `diagnostics_request` | The station answers with its report |

The station refuses everything else with a `fault` that names this page. A plugin cannot key the radio, tune it, set split, borrow the dial or the antenna, start a message, or write a contact into the log. That is so whether or not the station is armed.

What a plugin publishes carries its own name: `plugin_` and the `client` name in lowercase letters, digits and underscores, at most 32 characters. The station writes it, so a plugin cannot publish as one of the apps by mistake.

This is a rule between programs and not a wall. Every program that runs in the operator's account can reach the station, and one that lies about its peer name is taken for an app. Run only programs you trust.

## Versions

- **The same major version.** You can talk. A later minor version adds events and fields and takes none away, so skip an event `type` or a field you do not know.
- **A station older than the version you need.** Compare the minor number in `welcome` before you use what a later version added. A station before 1.23 does not know the name `plugin` and closes the connection without a `welcome`.
- **Another major version.** Stop, and tell the operator which versions met.

The station sends you only events that the version in your `hello` knows. The table in [Station API](station-api.md#versions) says what each version added.

## Rules

- Work without the station too, or say plainly that there is none. Do not start one.
- Try again after a lost connection, but not more than once in a few seconds.
- Give each observation an `event_id` that stays the same when you send it again.
- Place something on the map only by a position or locator that was reported. A callsign does not say where a station is.
- Do not send what you hear from the station to anyone without the operator's consent.

## Check it

`crates/fathom-stationd/tests/plugin.rs` runs the sample against a real station with a stand-in radio, a later version with an event it does not know, another major version, and a station that hangs up. It also checks each refusal on an armed station.
