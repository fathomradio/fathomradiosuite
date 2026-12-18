# FathomDigital

Keep digital modes in `crates/fathomdigital-modes`. CW belongs in FathomCW, transport in FathomModem and logging in FathomLogger. Keep decoding and the UI available without station or logger services.

Keep listeners on loopback, passive RX unkeyed, transmit watchdogs armed and callbacks ring-only. Use `N0CALL` and `FN31`. Supply locally generated golden vectors for encoders and report Pi 5 cost for DSP changes.

Follow [the workflow](CONTRIBUTING.md#workflow) starting with the tracking issue. Follow the repository’s licensing and fixture rules. Use the closest existing test to check the change, then run the [pre-PR checks](CONTRIBUTING.md#local-verification). Report what changed, what passed and what remains unverified.
