# FathomDigital

Start with the [tracking issue](CONTRIBUTING.md#workflow). Use [published specifications](CONTRIBUTING.md#clean-room-mit-and-denytoml) and only `N0CALL` and `FN31` in fixtures.

Keep digital modes in `crates/fathomdigital-modes`. Leave CW, transport and logging to their [owning apps](CONTRIBUTING.md#suite-boundaries). Decoding and the UI must work without station or logger services.

Keep sockets on loopback, passive receive unkeyed, transmit watchdogs armed and audio callbacks limited to the ring buffer. For new encoders, generate golden vectors locally. See [pre-PR checks and DSP measurements](CONTRIBUTING.md#local-verification).
