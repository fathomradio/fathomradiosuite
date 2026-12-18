# FathomModem

Keep the modem and TCP transport here. Operator chat and email UI belong in FathomDigital. Check [the wire format](docs/on-air-format.md) before changing frames. A change to version 3 semantics requires a new version.

Preserve loopback defaults, PTT guard, watchdog and release on panic or signal. Passive RX never sends PTT or rigctl `t`. Tests never key a radio.

Follow [the workflow](CONTRIBUTING.md#workflow) starting with the tracking issue. Follow the repository’s licensing and fixture rules. Use the closest existing test to check the change, then run the [pre-PR checks](CONTRIBUTING.md#testing). Report what changed, what passed and what remains unverified.
