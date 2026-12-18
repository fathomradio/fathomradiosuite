# Contributing to FathomSatellite

## Workflow

Find or open a tracking issue before starting. Cross-link related issues across repositories. Work on a topic branch from `main`. Keep each pull request focused and leave merging to the maintainer.

For a bug, reproduce the failure and add a regression test where practical. During development, run the smallest check that exercises the change. Review the diff and run the [pre-PR checks](#local-verification) before opening a pull request against `main`.

Use `Closes #N` for a completed issue or `Refs #N` for partial work. Describe the change and why it matters. List the OS, hardware, commands, results and anything untested. Update the issue as work changes and before handoff with decisions and reasons, the PR link, verification, blockers and remaining tasks.

Read the [architecture](docs/architecture.md) and [roadmap](docs/roadmap.md) before changing behavior. Use original MIT-compatible implementations from documented specifications and synthetic or redistributable fixtures. Reuse shared station, UI, map and DSP contracts where available.

## Local verification

Run [Verify](README.md#verify) and the [CLI example](README.md#try-it). Check the output against the supplied inputs. Open a ready-for-review PR after verification and identify any untested hardware.
