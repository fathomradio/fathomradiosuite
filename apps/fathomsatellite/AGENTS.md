# Contribution workflow

Read the architecture and roadmap in docs before changing behavior. Open or find a tracking issue before coding. Cross-link work in other suite repositories. Update the issue with decisions, test results and outstanding work before handoff.

Work on a topic branch. Run the checks in README.md, test the CLI example and review the diff. Open a ready-for-review pull request against main after verification. Link the issue, describe behavior and list tests, operating system and untested hardware. Leave merging to the maintainer.

Use original MIT-compatible implementations from documented specifications. Keep fixtures synthetic or redistributable. Reuse the shared station API, UI, map and DSP contracts when available. Keep local use independent of network services. Never access hardware from a preview or test. Keep radio, motion and transmit authority with the station owner.
