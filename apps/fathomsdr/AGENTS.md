# FathomSDR

Start with the [tracking issue](CONTRIBUTING.md#workflow). Follow the [rules for outside code](CONTRIBUTING.md#outside-code). Keep receiver planning in `crates/fathomsdr-core` and argument handling in `crates/fathomsdr-cli`. Test capture edges, overlapping channels and signed frequency offsets.

Keep SDR receive-only. Tests and previews run offline without hardware access. Leave device control to the station owner.

Run the [workspace checks](README.md#verify) and compare the [CLI example](README.md#try-it) with its expected output before opening a PR.
