# FathomLogger

Start with the [tracking issue](CONTRIBUTING.md#workflow). Follow the [rules for outside code](CONTRIBUTING.md#outside-code) and [fixture policy](CONTRIBUTING.md#fictional-callsigns).

Before changing behavior, check the [architecture](docs/architecture.md), [UI contract](docs/shared-ui-spec.md) and [roadmap](docs/roadmap.md). Keep SQLite authoritative offline. Preserve unknown fields and both POTA field sets on ADIF round trips.

Keep network targets opt-in and listeners on loopback. Never key the radio or claim another app’s rig port.

Run [Rust and web checks](CONTRIBUTING.md#local-verification) plus the [tests for the affected behavior](CONTRIBUTING.md#testing).
