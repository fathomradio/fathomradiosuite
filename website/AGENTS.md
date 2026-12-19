# Fathom Radio website

The build renders HTML before React hydrates. Check both states for content changes. The clock uses device UTC and the dial is illustrative.

Keep secrets out of client code and `public/`. Verify downloads while signed out before adding them to `src/software.ts`. Sync shared SVGs from [the foundation](README.md#publishing).

Use Node 24 and [build before testing](README.md#local-checks). Follow the [review checklist](CONTRIBUTING.md#local-verification). Local verification requires no deployment.
