# FathomLogger

Consult [architecture](docs/architecture.md), [UI contracts](docs/shared-ui-spec.md) and [roadmap](docs/roadmap.md) before changing behavior. Keep SQLite authoritative offline. Test ADIF round trips with unknown fields and both POTA field sets.

Keep network targets opt-in and listeners on loopback. Never key the radio or claim another app’s rig port. Use the fictional calls in the guide.

Follow [the workflow](CONTRIBUTING.md#workflow) starting with the tracking issue. Follow the repository’s licensing and fixture rules. Use the closest existing test to check the change, then run the [pre-PR checks](CONTRIBUTING.md#local-verification). Report what changed, what passed and what remains unverified.
