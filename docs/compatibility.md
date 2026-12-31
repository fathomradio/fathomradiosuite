# Suite compatibility

The apps listed below pin `fathomradio/fathom` in `[workspace.dependencies]`. CI checks out that same commit with `FATHOM_READ_TOKEN`. Move every `rev` and the CI `ref` together, and record the new commit here and in the app's tracking issue.

## Current pin

On 2026-12-31, three foundation commits are in use. Later versions of the station API only add to it. The first is under GPL-2.0-or-later, the other two are from before that move. Each of those apps takes the new license of the shared code with its next pin update ([#271](https://github.com/fathomradio/fathom/issues/271)).

| Commit | Apps |
| --- | --- |
| `5801d3f0b4957ccde603d15c5006c0bb9aefd1f8` (API 1.47) | FathomLogger ([#321](https://github.com/fathomradio/fathomlogger/pull/321)), FathomCW ([#267](https://github.com/fathomradio/fathomcw/pull/267)), FathomDigital ([#187](https://github.com/fathomradio/fathomdigital/pull/187)) |
| `1e3bea69bf1f801844d637db5b6c4c8fd60feb34` (API 1.47) | FathomSatellite ([#79](https://github.com/fathomradio/fathomsatellite/pull/79)), FathomSDR ([#60](https://github.com/fathomradio/fathomsdr/pull/60)) |
| `5e140917449f8ef17f12d3dafb021eb5246e544c` (API 1.36) | FathomModem ([#86](https://github.com/fathomradio/fathommodem/pull/86)) |

The suite check below passed all 16 scenarios on 2026-12-26 UTC on Linux x86_64 with the versions that FathomLogger, FathomCW, FathomModem and FathomDigital had that day, using its simulated radio. It has not been run again since the pin of 2026-12-31. It does not start FathomSatellite or FathomSDR.

| Item | Version |
| --- | --- |
| Station protocol (`fathom_ipc::VERSION`) | `0.1.0` |
| Station API (`ApiVersion::CURRENT`) | `1.47`; see [station-api.md](station-api.md) |
| Frame format (`FIPC` header byte) | `1` |
| Station port | `127.0.0.1:7311` |

| App | Shared crates used | Toolchain | Station use |
| --- | --- | --- | --- |
| FathomLogger | `fathom-ipc`, `fathom-adif`, `fathom-callsign`; web: `@fathom/theme`, `@fathom/ui` | 1.97.0 | Probes the station. Logs with or without it. Stores a bus contact once per `event_id`, or per fingerprint without one. Keeps activity notices when the operator asks. Answers a lookup that another app asks for. |
| FathomCW | `fathom-callsign`, `fathom-pskreporter`, `fathom-client`, `fathom-ipc`, `fathom-rig` (under its own `fathomcw-rig`), `fathom-dsp` (decoder FFTs), `fathom-audio` (server capture; the desktop keeps its own, [#40](https://github.com/fathomradio/fathom/issues/40)); web: `@fathom/theme`, `@fathom/ui`, `@fathom/waterfall` | stable | Publishes confirmed spots, each with an `event_id`, when the station answers. Sends CW under a lease, only while the operator armed it, and tells what became of each request from 1.35. |
| FathomDigital | `fathom-audio`, `fathom-dsp`, `fathom-fec`, `fathom-rig`, `fathom-client`, `fathom-ipc`, `fathom-stream`, `fathom-stationd` (tests) | 1.97.0 | `send` keys through the station lease when it answers, otherwise only through a loopback rigctld the operator names. Tells the station how each file transfer goes. Asks for a lookup after a press. |
| FathomModem | `fathom-rig`, `fathom-audio` (not on Linux), `fathom-fec`, `fathom-client`, `fathom-ipc`, `fathom-stream` | stable | `--ptt station` keys through the station lease. `--ptt rigctld` is refused while a station runs. |
| FathomSDR | `fathom-dsp`, `fathom-ipc`, `fathom-stream`; web: `@fathom/theme`, `@fathom/ui`, `@fathom/waterfall` | stable | Publishes signals found by a scan as map observations when asked. Receive only. |
| FathomSatellite | `fathom-ipc`, `fathom-audio`, `fathom-stream`, `fathom-stationd` (tests); web: `@fathom/theme`, `@fathom/ui`, `@fathom/map` | stable | Publishes map observations when asked. Follows a pass with the dial, the antenna and, on an armed station, the uplink, only under a tracking lease the operator allowed on the station's panel. Tells the station when it records. Never keys. |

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
| FathomDigital | Not part of that run. The [suite check](#suite-check) covers `send` since 2026-12-22 | `send` refuses unless a loopback rigctld is named |

The station ran passive (no `--arm-tx`) for the CW run, and armed with a 20 s watchdog and the dummy rigctld for the Logger and Modem runs.

## Suite check

`fathom-suitecheck` starts the station in process with a fake rigctld. It records the rig commands and prints a Markdown report. It does not open a serial port or a sound card, and it never keys a real transmitter.

With sibling checkouts and default Cargo target directories, run from `fathom/`. Build each app from its own directory so Rust selects its toolchain. For custom target directories, pass the actual binary paths.

```bash
(cd ../fathomlogger && cargo build -p fathomlogger-cli)
(cd ../fathomcw && cargo build -p fathom-server --release)
(cd ../fathommodem && cargo build -p fathommodem --release)
(cd ../fathomdigital && cargo build -p fathomdigital-cli)
cargo run -p fathom-suitecheck -- \
  --logger ../fathomlogger/target/debug/fathomlogger \
  --cw ../fathomcw/target/release/fathom \
  --modem ../fathommodem/target/release/fathommodem \
  --digital ../fathomdigital/target/debug/fathomdigital-cli
```

Run this check separately from the Modem workspace tests, which need the default station port free.

**Modem fixture.** Modem reserves `N0CALL` for `--sim`, so the checker passes `K1AMXT` to its `serve` scenarios. Keep the station path enabled to exercise the lease and refusal checks.

Leave out an app path to skip that app. FathomLogger and FathomCW find the station only at `127.0.0.1:7311`, so their checks are skipped while that port is in use. Use release builds for both time-sensitive checks. CW receives its test passband at twice real time, and a debug Modem can miss the ten-second keying deadline. `cargo test -p fathom-suitecheck` runs the scenarios that need no app binary.

| Scenario | What it checks |
| --- | --- |
| Passive station sends no PTT | A passive station refuses a lease, publishes the dial, and sends only `f` and `m` |
| Lease keys and unkeys through CAT | `T 1` and then `T 0` reach the radio for a lease holder |
| Watchdog unkeys a long key | The station unkeys at its limit and publishes `ptt_released` with reason `watchdog` |
| Owner crash unkeys | A lease holder killed with SIGKILL while keyed is unkeyed, with reason `disconnect` |
| Stalled CAT recovers | While the radio does not answer, a new client still gets its welcome within 1 s. Once the radio answers again, it ends up unkeyed |
| CAT disconnect reconnects | When rigctld drops the connection, the station reconnects and reads the dial again |
| Logger station status | `fathomlogger station` prints `connected`, then `standalone` once the station stops |
| CW spots on the bus | `fathom serve --raw-s16` puts confirmed spots on the bus and sends no PTT command |
| Modem `rig-status` is passive | Only `f` and `m` reach the radio |
| Modem keys through the station lease | A KISS frame keys and then unkeys the radio through `--ptt station` |
| Modem `--ptt rigctld` refused | It is refused while a station runs, and sends no PTT command |
| Modem `--ptt station` with no station | It stops with an error |
| Digital keys through the station lease | `send` keys once and unkeys |
| Digital refused | A passive station refuses `send`, and a `rigctld` named beside it is not keyed. With no station and none named, there is no transmitter |
| Digital interrupted while keyed | SIGTERM during a long message unkeys |

Run on Linux x86_64 on 2026-12-18 against the station from this branch, with FathomLogger `b6c6d4e`, FathomCW `07657a7`, and FathomModem `d978c98`. Those apps pin `fathom` at `545e561`. All twelve scenarios passed. CW placed 3 spots on the bus. The Modem key lasted 141 ms. A stalled radio delayed a new client's welcome by 0 ms, and the radio was unkeyed 2.3 s after it answered again.

Run again on Linux x86_64 on 2026-12-19 against the station with API 1.2, with FathomLogger `18bb185`, FathomCW `ed1474f`, and FathomModem `ad502c9`, which still speak 1.1. All twelve scenarios passed. One earlier run missed the Modem keying deadline under load, and passed on three reruns. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 1 ms, and the radio was unkeyed 2.5 s after it answered again.

Run on Linux x86_64 on 2026-12-19 at `6b8192b` with the repinned apps: FathomLogger `cb9b383`, FathomCW `4d8c78a` and FathomModem `262d86b`. All twelve scenarios passed. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 0 ms, and the radio was unkeyed 2.4 s after it answered again.

Run on Linux x86_64 on 2026-12-19 at `6e1194b` with the repinned apps: FathomLogger `6ecb699`, FathomCW `b704564` and FathomModem `31b8196`. All twelve scenarios passed. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 4 ms, and the radio was unkeyed 2.5 s after it answered again.

Run on Linux x86_64 on 2026-12-19 at `645794b` with the repinned apps: FathomLogger `7622393`, FathomCW `2be9bd1` and FathomModem `c4c7499`. All twelve scenarios passed. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 4 ms, and the radio was unkeyed 2.3 s after it answered again.

Run on Linux x86_64 on 2026-12-19 at `a100b5e` with the repinned apps: FathomLogger `9530875`, FathomCW `0922a7a` and FathomModem `ed62c4d`. All twelve scenarios passed. CW placed 3 spots on the bus. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 5 ms, and the radio was unkeyed 2.5 s after it answered again.

Run on Linux x86_64 on 2026-12-22 at `c4460b1` with FathomLogger, FathomModem and FathomDigital at the pull requests above, and FathomCW `b3bff00`, which pins `504e508`. All sixteen scenarios passed. CW placed 3 spots on the bus. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 4 ms, and the radio was unkeyed 2.4 s after it answered again.

Run on Linux x86_64 on 2026-12-22 at `89410b8` with FathomLogger `5dadc45`, FathomCW `4ce653d`, FathomModem `8b27aaa` and FathomDigital `2bac6df`. All sixteen scenarios passed. CW placed 3 spots on the bus. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 2 ms, and the radio was unkeyed 2.5 s after it answered again.

Run on Linux x86_64 on 2026-12-22 at `279dad3` with FathomLogger `9dc191f`, FathomCW `4ce653d`, FathomModem `8b27aaa` and FathomDigital `2bac6df`. All sixteen scenarios passed. CW placed 3 spots on the bus. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 5 ms, and the radio was unkeyed 2.3 s after it answered again.

Run on Linux x86_64 on 2026-12-23 at `58d5bfc` with FathomLogger `7913c9e`, FathomCW `ec4fcef`, FathomModem `8b7b43f` and FathomDigital `efe568d`. All sixteen scenarios passed. CW placed 3 spots on the bus. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 4 ms, and the radio was unkeyed 2.3 s after it answered again.

Run on Linux x86_64 on 2026-12-23 at `2720a47` with FathomLogger `9cb350a` and the same versions of the other three. All sixteen scenarios passed.

Run on Linux x86_64 on 2026-12-23 at `515360c` with FathomLogger `9bac21b` and the same versions of the other three. All sixteen scenarios passed. `fathom-voice` also played a message through this station, keying and unkeying Hamlib's dummy radio, with a sound device that discards everything.

Run on Linux x86_64 on 2026-12-26 at `9914c6c` with FathomLogger `fd5ba34`, FathomCW `4f3d5f9`, FathomModem `890587c` and FathomDigital `c543abf`. All sixteen scenarios passed. CW placed 4 spots on the bus. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 2 ms, and the radio was unkeyed 2.5 s after it answered again.

Run on Linux x86_64 on 2026-12-26 at `bd190d6` (API 1.47) with FathomLogger `3b6285c`, FathomCW `0a50312`, FathomModem `890587c` and FathomDigital `c543abf`. All 16 scenarios passed. The Modem key lasted 131 ms. A stalled radio delayed a new client's welcome by 4 ms, and the radio was unkeyed 2.3 s after it answered again.

A stalled radio used to stop the station from serving its clients. Polling and tuning now run on their own thread, and the watchdog, lease expiry and a disconnect send the unkey without waiting for the radio to answer. A client's own `ptt_key` or `ptt_unkey` still waits up to 2 s for the radio.

### Portable check

`--portable` runs the apps with no network, radio, station or account. It works on Linux, in a network namespace that has only the loopback interface. A packet for any other computer has no route there, and the kernel counts it. The check fails when an app raises that count or looks up a name. First it sends one such packet itself, to prove that the count works.

```bash
cargo build -p fathom-suitecheck
unshare -rn sh -c 'ip link set lo up && target/debug/fathom-suitecheck --portable \
  --logger ../fathomlogger/target/debug/fathomlogger \
  --cw ../fathomcw/target/release/fathom \
  --modem ../fathommodem/target/release/fathommodem \
  --digital ../fathomdigital/target/debug/fathomdigital-cli \
  --satellite ../fathomsatellite/target/debug/fathomsatellite \
  --sdr ../fathomsdr/target/debug/fathomsdr'
```

Logger imports, finds and exports a contact. CW copies a passband from a file and from live audio. Modem carries a file through audio. Digital reads its own RTTY. Satellite predicts passes from a stored file and serves its page. SDR records test signals. Each app gets an empty home folder, so your settings and logs stay as they are.

Run on Linux x86_64 on 2026-12-23 with FathomLogger `7b5bb9e`, FathomCW `fc3c352`, FathomModem `8b7b43f`, FathomDigital `4a148b7`, FathomSatellite `5a1159d` and FathomSDR `27209a4`. All passed, with no packet for another computer and no name looked up. The desktop windows are not part of it.

Run again on 2026-12-26 with FathomLogger `fd5ba34`, FathomCW `4f3d5f9`, FathomModem `890587c`, FathomDigital `c543abf`, FathomSatellite `643d73d` and FathomSDR `a9daef7`. All passed, with no packet for another computer and no name looked up.

## Not yet covered

- Hosted CI. The local runs did not verify the private checkout with `FATHOM_READ_TOKEN` ([#8](https://github.com/fathomradio/fathom/issues/8)).
- macOS and Windows runs. Modem's non-Linux audio was cross-checked for `x86_64-pc-windows-gnu` only.
- Real radios, sound cards, and the Raspberry Pi 5. Those belong to [the checks with equipment](https://github.com/fathomradio/fathom/issues/7).
- The CW desktop shell uses the same spot publisher as the listener. The suite check exercises only the `fathom serve` path.
