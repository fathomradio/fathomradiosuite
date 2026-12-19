# Contributing to the Fathom Radio website

## Workflow

Use a topic branch and link related work in the pull request. For brand changes, sync the source artwork from `fathom` as described in [Publishing](README.md#publishing). Keep release metadata in `src/software.ts`.

## Local verification

Follow [Local checks](README.md#local-checks) with Node 24. Build before testing so the tests inspect fresh output. For layout changes, check the preview at narrow and wide widths. Include the results and any untested states in the pull request.

For routing or header changes, check the [Worker package](README.md#cloudflare-workers-builds) locally with `npx wrangler deploy --dry-run`. Keep deployment credentials in Cloudflare.
