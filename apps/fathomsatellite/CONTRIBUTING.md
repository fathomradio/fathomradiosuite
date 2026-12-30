# Contributing to FathomSatellite

## Workflow

1. Find or open a tracking issue before starting. Link related issues across repositories.
2. Branch from `main` and keep the PR focused on one topic. For a bug, reproduce it and add a regression test where practical. Run focused tests as you work.
3. Review the diff and run the [local checks](#local-verification). Open a ready-for-review pull request against `main` with `Closes #N` for completed work or `Refs #N` for partial work. Leave merging to the maintainer.
4. Explain what changed and why. Include commands, results, OS, hardware and untested areas in the PR. Keep the issue current through handoff. Link the PR and summarize results, decisions, reasons, blockers and remaining work so others can resume without chat history.

Read the [architecture](docs/architecture.md) and [roadmap](docs/roadmap.md) before changing behavior. Use synthetic or redistributable fixtures. Reuse shared station, UI, map and DSP contracts where available.

Keep the CLI usable offline. Tests and previews never access hardware. The station owner controls the radio, motion and transmission.

## Outside code

The license is GPL-2.0-or-later. Contributions are accepted under GPL-2.0-or-later.

Implement from documented specifications where they exist. You may also reuse, port or translate code from another project when its license lets us offer it under GPL-2.0-or-later: MIT, BSD, ISC, Zlib, Boost, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

- Read the license in the file itself, since one project can hold several.
- Keep its copyright lines and license notice in the file. Name the project, version and license there, and add it to [NOTICE.md](NOTICE.md).
- Say in the pull request what was taken and from where.
- Code under Apache-2.0 alone, or under version 3 of the GPL, alone or "or later", needs the maintainer's decision before it is copied. It would put the source of that app under version 3. A library under Apache-2.0 is fine as a dependency.
- Never use proprietary or leaked source, code without a license, or code under GPL-2.0-only.

Third-party dependencies must pass `cargo deny check`. [deny.toml](deny.toml) is the allow list: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, Unicode-DFS-2016, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

## Local verification

Run the [workspace checks](README.md#verify) and compare the [CLI example](README.md#try-it) with the documented output.

For preview changes, test the exact acquisition and loss times. A pass includes acquisition and excludes loss. Negative radial speed raises the received frequency. Keep this preview separate from uplink commands.
