# Instructions for coding agents

FathomDigital is the digital-modes application in the Fathom amateur-radio suite, next to [FathomCW](https://github.com/fathomradio/fathomcw), [FathomModem](https://github.com/fathomradio/fathommodem), and [FathomLogger](https://github.com/fathomradio/fathomlogger). The shared core is [fathomradio/fathom](https://github.com/fathomradio/fathom). All four applications are MIT-licensed Rust programs and are meant to feel like one application. CW stays in FathomCW.

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for workflow, commit text, tests, and the product rules. These rules are not optional for an agent:

- **Clean-room MIT.** Implement modes from published specifications, papers, and standards. Do not copy, translate, or port source from GPL or LGPL programs (WSJT-X, JTDX, WSJT-Z, JS8Call, fldigi, QSSTV, and similar). Do not add a dependency whose license is outside `deny.toml`. Hamlib, when it arrives, is linked dynamically or run as `rigctld`, never vendored.
- **No proprietary waveforms.** Do not implement VARA, PACTOR, CLOVER, or G-TOR. Those stay external TNC bridges. ARDOP and the open HF data modem live in FathomModem; this repo owns the session, not that waveform.
- **Cross-suite parity.** A better DSP primitive, waterfall shader, theme token, or chrome convention is a suite change. Update `docs/shared-ui-spec.md` (or the matching doc in the repo that owns the change) and name the follow-up for the other Fathom apps. Do not fork a local look.
- **Hot path.** The audio callback only pushes or pops a lock-free ring. No locks, no allocation, no decoding on that thread.
- **Network and transmit.** Bind loopback unless the operator opts into a LAN address. Do not key the radio unless the operator started that transmission. No telemetry. Internet spotting and Winlink network access stay off until the operator turns them on.
- **Tests.** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` must pass. A mode that can encode gets a golden WAV under `crates/fathomdigital-modes/tests/vectors/`, generated here, not taken from a GPL tree.
- **Callsigns in fixtures.** Use `N0CALL` and grid `FN31` only. No real callsigns, names, or locations.
- **Style.** Comments say what the code does. No review-note history, no chat links, and no `Co-authored-by` trailers.
