# FathomSDR

Keep receiver planning in `crates/fathomsdr-core` and argument handling in `crates/fathomsdr-cli`. Test capture edges, channel overlap and signed offsets with synthetic inputs.

Keep the CLI usable offline. Tests and previews never access hardware. The station owner controls radio access, motion and transmission.

Follow [the workflow](CONTRIBUTING.md#workflow) starting with the tracking issue. Follow the repository’s licensing and fixture rules. Use the closest existing test to check the change, then run the [pre-PR checks](CONTRIBUTING.md#local-verification). Report what changed, what passed and what remains unverified.
