# FathomSatellite

Start with the [tracking issue and clean-room rules](CONTRIBUTING.md#workflow). Keep pass calculations in `crates/fathomsatellite-core` and argument handling in `crates/fathomsatellite-cli`. Test pass boundaries and both signs of radial speed with fixed timestamps.

Run previews and tests offline without hardware. Never use a predicted downlink as an uplink command. The station owner controls radio access, motion and transmission.

Run the [workspace checks](README.md#verify) and compare the [CLI example](README.md#try-it) with its expected output before opening a PR.
