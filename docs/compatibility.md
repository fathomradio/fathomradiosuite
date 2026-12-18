# Suite compatibility

Each app pins the shared foundation at one reviewed commit of `fathomradio/fathom`. The pin sits in the app's `[workspace.dependencies]`, and the app's CI checks out the same commit with `FATHOM_READ_TOKEN`. Move every `rev` and the CI `ref` together, and record the new commit here and in the app's tracking issue.

## Current pin

Foundation commit `545e5613579bda47d9974db209f182098718f0b4`. It differs from `5816f9e`, where the runs below were made, only in the web packages.

| Item | Version |
| --- | --- |
| Station protocol (`fathom_ipc::VERSION`) | `0.1.0` |
| Frame format (`FIPC` header byte) | `1` |
| Station port | `127.0.0.1:7311` |

| App | Shared crates used | Toolchain | Station use |
| --- | --- | --- | --- |
| FathomLogger | `fathom-ipc`, `fathom-adif`, `fathom-callsign`; web: `@fathom/theme`, `@fathom/ui` | 1.89.0 | Probes the station. Logs with or without it. |
| FathomCW | `fathom-callsign`, `fathom-pskreporter`, `fathom-client`, `fathom-ipc`; web: `@fathom/theme`, `@fathom/waterfall` | stable | Publishes confirmed spots when the station answers. Never asks for a PTT lease. |
| FathomDigital | `fathom-audio`, `fathom-dsp`, `fathom-fec`, `fathom-rig`, `fathom-client` | 1.83.0 | Transmit keys through the station lease when it answers, otherwise through a loopback rigctld. No transmit path is wired yet. |
| FathomModem | `fathom-rig`, `fathom-audio` (not on Linux), `fathom-fec`, `fathom-client`, `fathom-ipc` | stable | `--ptt station` keys through the station lease. `--ptt rigctld` is refused while a station runs. |

Apps that pin a different commit are not checked against this table.

## Daemon present and absent

Run on Linux x86_64 (Ubuntu 24.04.5, Hamlib 4.5.5) on 2026-12-18. The radio was Hamlib's dummy model 1 behind `rigctld -m 1 -P RIG`; the dummy refuses PTT without `-P RIG`. Sound was ALSA `null`. No real radio, sound card, or antenna was used. A bus observer connected as a Logger peer and printed every event.

| App | Station running | Station stopped |
| --- | --- | --- |
| FathomLogger `fathomlogger station` | `connected` | `standalone`; logging is unaffected |
| FathomCW `fathom serve --raw-s16` with the built-in passband | 3 telnet spots, and the same 3 as `spot` events from `fathom_cw` | 3 telnet spots; no error |
| FathomModem `serve --ptt station` | Lease 1 granted. A KISS frame on `8302` gave `ptt_state` keyed, then unkeyed | Refused: `station at 127.0.0.1:7311: Connection refused` |
| FathomModem `serve --ptt rigctld` | Refused: the station owns the radio, use `--ptt station` | Serves `8300`–`8303` and keys through rigctld |
| FathomModem `rig-status` against rigctld | A rigctld trace shows `get_freq` and `get_mode` only; no PTT set or query | Same |
| FathomDigital | No binary opens the station yet. `transmit_switch` is tested against an in-process `fathom-stationd`. | Same tests cover the rigctld fallback and the no-transmitter error |

The station ran passive (no `--arm-tx`) for the CW run, and armed with a 20 s watchdog and the dummy rigctld for the Logger and Modem runs.

## Not yet covered

- Hosted CI. Jobs on every repository stop before they start because of billing, so the private checkout with `FATHOM_READ_TOKEN` is not verified in CI ([#8](https://github.com/fathomradio/fathom/issues/8)).
- macOS and Windows runs. Modem's non-Linux audio was cross-checked for `x86_64-pc-windows-gnu` only.
- Real radios, sound cards, and the Raspberry Pi 5. Those belong to [Wave 5](https://github.com/fathomradio/fathom/issues/7).
- The CW desktop shell does not publish spots to the station yet; only the `fathom serve` listener does.
