# FathomModem

Start with the [tracking issue](CONTRIBUTING.md#workflow). Follow the [clean-room rules](CONTRIBUTING.md#clean-room-mit-and-denytoml) and [callsign list](scripts/example-calls.txt).

Keep modem and TCP transport here. Operator chat and email belong in FathomDigital. Check the [on-air format](docs/on-air-format.md) before changing frames. Any change to version 3 semantics requires a new version.

Preserve loopback defaults, the PTT guard, watchdog and release on panic or signal. Passive receive never sends PTT or rigctl `t`. Tests never key a radio.

Run the [pre-PR checks](CONTRIBUTING.md#testing) and compare simulator results for modem or FEC changes.
