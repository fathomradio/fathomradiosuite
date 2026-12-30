# Contributing to FathomSatellite

## Workflow

1. Find or open a tracking issue before starting. Link related issues across repositories.
2. Branch from `main` and keep the PR focused on one topic. For a bug, reproduce it and add a regression test where practical. Run focused tests as you work.
3. Review the diff and run the [local checks](#local-verification). Open a ready-for-review pull request against `main` with `Closes #N` for completed work or `Refs #N` for partial work. Leave merging to the maintainer.
4. Explain what changed and why. Include commands, results, OS, hardware and untested areas in the PR. Keep the issue current through handoff. Link the PR and summarize results, decisions, reasons, blockers and remaining work so others can resume without chat history.

Read the [architecture](docs/architecture.md) and [roadmap](docs/roadmap.md) before changing behavior. The license is GPL-2.0-or-later. Contributions are accepted under GPL-2.0-or-later. Use original implementations from documented specifications and synthetic or redistributable fixtures. Reuse shared station, UI, map and DSP contracts where available.

Keep the CLI usable offline. Tests and previews never access hardware. The station owner controls the radio, motion and transmission.

## Local verification

Run the [workspace checks](README.md#verify) and compare the [CLI example](README.md#try-it) with the documented output.

For preview changes, test the exact acquisition and loss times. A pass includes acquisition and excludes loss. Negative radial speed raises the received frequency. Keep this preview separate from uplink commands.
