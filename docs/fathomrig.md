# FathomRig

FathomRig is the experimental native radio-control backend in [fathom-rig](../crates/fathom-rig/src/native/mod.rs). The station enables the crate’s `native` feature and owns the CAT session. Library users can set `Config::native` with the other backend left at its default. Apps can read the dial and request tuning over the [station API](station-api.md). Existing Hamlib, rigctld, XML-RPC and Kenwood configurations keep their behavior. No app changes backend automatically.

## Try it without hardware

From the repository root, list profiles and run the bridge, serial and station tests. The serial pair test uses Unix pseudo-terminals. No test needs access to a radio.

```sh
cargo run -p fathom-stationd -- --list-native
cargo test -p fathom-rig --features native native::
cargo test -p fathom-stationd --test native
cargo test -p fathom-client --test diagnostics native_cat
```

## Connect one receiver

**Keep transmit disabled at the equipment.** These profiles cannot send PTT or request its state. Opening a serial port can still change control lines through the OS or adapter. Do not use a cable or port wired for RTS or DTR keying. Stop other owners of the same port first. Disable text echo and automatic status output on ASCII links. For the ASCII profiles, select VFO A before connecting and keep it selected. Mode commands can affect the selected VFO.

Use the model, port, baud rate and address configured on the radio. Serial connections use 8N1 without hardware flow control. The following example names the usual address of the IC-7300 in hex. Run the diagnostic first. It reads frequency and mode once, prints the selected profile and elapsed time, then exits. It does not identify the connected hardware.

```sh
cargo run -p fathom-stationd -- check-native --native ic-7300 --device /dev/ttyUSB0 --baud 19200 --civ-address 94
cargo run -p fathom-stationd -- --native ic-7300 --device /dev/ttyUSB0 --baud 19200 --civ-address 94
```

For a transparent serial bridge, replace the device and baud options with a loopback socket carrying the radio's raw bytes. A rigctld server speaks a different protocol. Keep using `--rigctld` for that server. `--cat LINK` takes the same transports as one string, such as `--cat rigctld:127.0.0.1:4532` or `--cat kenwood:/dev/ttyUSB0,9600`; every network host there must be loopback.

### An Icom radio on your network

The IC-705, IC-7610, IC-7850 and IC-9700 have a network connection of their own, which needs no cable to the computer. Turn on **Network Control** in the radio's network settings, and set a network user and password there. Put the two into a file that only you can read, the user on the first line and the password on the second:

```sh
fathom-stationd check-native --native ic-705 --network 192.168.1.20 --network-login ~/.config/fathom/radio-login
fathom-stationd --native ic-705 --network 192.168.1.20 --network-login ~/.config/fathom/radio-login --scope
```

- The control port is 50001 unless the address has another, such as `192.168.1.20:50011`. The CI-V port is the next number.
- **Use it on a network you trust.** The radio's protocol hides the user and the password with a fixed table and does not encrypt anything. Only IPv4 addresses of a private network are taken. To reach a radio from elsewhere, use a VPN.
- It is receive only, like all native CAT. The port for sound is never opened, so nothing is sent to the radio but CI-V. Take the sound another way.
- The radio takes one program at a time. The station logs out when it stops. A station that is killed cannot, and the radio can refuse a login until it noticed or was switched off and on.
- Lost packets are asked for again. When the radio says nothing for five seconds, the station connects again.
- Tested with a made-up radio only.

### A managed rigctld never outlives the app

A rigctld started by `Managed` or `RigctldManager` stops on drop, on panic, on SIGINT, SIGTERM and SIGHUP, and with a closed Windows console. It also stops when the app is killed outright:

- **Linux:** the kernel sends it SIGTERM when its parent dies (`PR_SET_PDEATHSIG`).
  - Every child is started from one long-lived thread, because the signal follows the forking thread.
  - A child whose parent died before the request took effect refuses to start.
- **Windows:** it joins a job object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so the system ends it when the app's process ends.
- **Every platform, and the only means on macOS:** a note per port records the child's pid, its program and the pid of the process that started it. The notes live in `$XDG_RUNTIME_DIR/fathom`, `~/.local/state/fathom`, `~/Library/Caches/Fathom` or `%LOCALAPPDATA%\Fathom`, and `FATHOM_STATE_DIR` overrides the folder.
  - The next start on that port stops the rigctld when its starter is gone and the process is still a rigctld serving that port.
  - A rigctld someone else started is never stopped.

These are the only system calls in `fathom-rig` outside the Hamlib loader that need `unsafe`. They live in `src/leftover.rs`, each with its reason beside it.

```sh
cargo run -p fathom-stationd -- check-native --native ts-590sg --cat-bridge 127.0.0.1:9600
```

An FTDX10 on its USB port, at the speed set in its CAT RATE menu:

```sh
cargo run -p fathom-stationd -- check-native --native ftdx10 --device /dev/ttyUSB0 --baud 38400
```

An open failure leaves the daemon on the standalone shadow dial. Check the startup reason and station report before relying on a dial value. An interrupted poll marks CAT as unanswered. When an open port is lost, the station opens the same port again every two seconds and reads the dial once it is back. A radio that only stays silent keeps its port open. The diagnostic exits with an error if it cannot read both fields. No command is replayed automatically. A failed multi-command tune can leave the hardware partially changed. Read it back before retrying.

## Experimental coverage

All profiles have synthetic tests only. No row establishes physical compatibility. The station reports the selected profile as `fathomrig/<id>`. It polls frequency and base mode, verifies requested changes by reading back both fields, and rejects split, nonzero passband requests and transmit arming. A base mode does not establish a separate data-mode flag or filter setting. The radio can impose narrower limits than the profile's numeric bounds.

| Profiles | Station dial | Mode | VFO B in the Rust session |
| --- | --- | --- | --- |
| `ic-705`, `ic-718`, `ic-746pro`, `ic-756proiii`, `ic-7000`, `ic-7100`, `ic-7200`, `ic-7300`, `ic-7300mk2`, `ic-7410`, `ic-7600`, `ic-7610`, `ic-7700`, `ic-7760`, `ic-7800`, `ic-7850`, `ic-9100`, `ic-9700` | Selected dial, five-byte packed BCD, CI-V 03 and 05 | CI-V 04 and 06 | No |
| `ftdx10`, `ftdx101`, `ft-710`, `ft-891`, `ft-991a`, `ftx-1`, `ft-950`, `ft-2000`, `ftdx1200`, `ftdx3000`, `ftdx5000` | FA, 8 or 9 digits | MD0 | FB, read and write |
| `ft-450` | FA, 8 or 9 digits | MD0 | No, it changes only the selected VFO |
| `ts-480`, `ts-570`, `ts-590s`, `ts-590sg`, `ts-870s`, `ts-2000` | FA, 11 digits | MD | FB, read and write |
| `ts-890s` | FA, 11 digits | SF0, which carries frequency and mode | FB, read and write |
| `ts-990s` | FA, 11 digits | OM0 | FB, read and write |
| `x108g`, `x5105`, `x6100`, `x6200`, `g90` (Xiegu) | Selected dial, five-byte packed BCD, CI-V 03 and 05 | CI-V 04 and 06 | No |
| `tx-500` (Lab599), `qmx` (QRP Labs), `flex-6000` (FlexRadio) | FA, 11 digits | MD | FB, read and write |
| `k2`, `k3`, `k3s`, `k4`, `kx2`, `kx3` | FA, 11 digits | MD | FB, read and write |

- **Sources.** The commands of the IC-7300, TS-590SG, FT-991A and K3 come from their makers' references, and those of the FTDX101 from Yaesu's CAT manual 1912-D. The other rows come from Hamlib, as [the profile table](../crates/fathom-rig/src/native/profiles.rs) says.
- **CI-V address.** Each Icom profile starts from the radio's usual address. `--civ-address` names another one.
- **FlexRadio.** `flex-6000` speaks to the CAT port that the radio's own program opens on the computer: a serial port of its own, or a TCP port given with `--cat-bridge`.
- **Digits.** `ftdx101`, `ft-991a` and `ftx-1` take nine digits. For the other Yaesu profiles the radio's own reply shows whether it uses eight or nine. Nothing is written before that reply, and no other length is accepted.
- **TS-990S.** OM0 reads the main band but sets the band that is being operated. Keep the main band selected. A mode that lands on the other band is reported as an error.
- **Data modes.** `DATAU` and `DATAL` are modes of their own on the QMX and the FLEX-6000, and with `DATAFM` on the Yaesu radios, the TS-890S and the TS-990S, where `DATA2U` and `DATA3U` name its other two inputs. On an Icom, the TS-590S and the TS-590SG data is a separate switch that is not read.
- **Receiver controls.** `ic-7300` alone also has the raw S-meter, AF and RF gain, squelch, noise reduction, inner and outer passband tuning, CW pitch, noise blanker and notch controls.
- **Band scope.** `ic-705`, `ic-7300`, `ic-7300mk2`, `ic-7610`, `ic-7760`, `ic-7850` and `ic-9700` send their [band scope](station-api.md#band-scope) with `--scope`.

`--list-native` prints the mode names of each profile. The receiver controls in [the CI-V module](../crates/fathom-rig/src/native/civ.rs) return raw device values. They are library calls only. Apps must leave the physical port with the station owner.

## Parity and rollout

Track coverage by model, firmware, transport, operating system and operation. For each comparison, record the reference release, settings, read and write results, error behavior, timing and any unsupported cells. Keep unsupported, untested and failed results distinct. Derive protocol implementations from published manufacturer specifications and independent observations or from code that the [rules for outside code](../CONTRIBUTING.md#outside-code) allow.

| Area | Working today | Evidence still required |
| --- | --- | --- |
| Model coverage | 52 explicit profiles, no port scanning | Compare installed Hamlib models and published controller support lists, add model-specific commands and firmware variants |
| Receiver | Dial, mode and selected library controls | Verify both VFOs, active receiver, filters, data modes, gains, meters, DSP, RIT, antennas, memories, scan and the band scope |
| Transmitter | Existing station lease and watchdog on supported backends | Native split, XIT, power, ATU, keyer, VOX and PTT. Prove disconnect, crash, stalled CAT, watchdog and emergency release with simulated loads before any hardware trial |
| Interoperability | Existing rigctld and XML-RPC clients remain available | Test rigctld server commands and error codes, flrig XML-RPC methods and callbacks, OmniRig Windows COM events, profiles and multi-radio clients independently |
| Operator tools | Profile listing, one-shot checks and station reports | Capability-driven controls, saved configurations, device changes, tracing, accessible desktop controls and simultaneous receivers |
| Station equipment | Single station owner | Network radios, satellite tracking, rotators, amplifiers, tuners, antenna switching and multi-station arbitration |
| Reliability | Bounded replies, readback, fake devices and lease refusal | Run repeated disconnects, delayed replies, unsolicited events and long sessions on Linux, Windows, macOS and Pi 5. Compare p50 and p95 latency, CPU, memory and missed updates with the same radio and baud rate |

A model can become preferred only for operations verified on equipment against the chosen reference versions. Keep an explicit Hamlib selection, preserve saved configurations and never switch a backend during a transmit lease. Publish the validated hardware results before changing any default. A protocol test alone is insufficient for promotion.
