# Fathom Radio

Public site for https://www.fathomradio.com. React and TypeScript run through Vite. The build renders the homepage to static HTML before hydration. The UTC clock uses the visitor's device. The illustrated dial does not report live activity.

See [Contributing](CONTRIBUTING.md) for review and verification.

## Local checks

Use Node 24. From the repository root, install dependencies and verify the production output.

```bash
npm ci
npm run build
npm test
```

Use `npm run dev` for development and `npm run preview` to inspect the build. Workers Static Assets applies `public/_headers` at deployment.

## Cloudflare Workers Builds

Use the repository root and production branch `main`. The `.node-version` file selects Node 24.

- Build with `npm run build && npm test`.
- Deploy with `npx wrangler deploy`. The existing `npx wrangler deploy --assets ./dist` command also works.
- If branch previews are enabled, use `npx wrangler versions upload`.

The Worker name, compatibility date and static asset routing live in `wrangler.json`. Check packaging locally with `npx wrangler deploy --dry-run` after building. Keep deployment credentials in Cloudflare. The site requires no runtime secrets. Verify the homepage, security headers and a missing URL on the deployed domain.

## Publishing

Visitors can read every file in `public/` and all client code. Keep the releases in `src/software.ts` empty until downloads are public. Verify the tag page and assets signed out, then add one entry per released app with its id, display version and exact tag. Check the development label and descriptions at launch. Never expose a private token in Vite variables.

The SVGs in `public/brand` come from [the shared brand assets](https://github.com/fathomradio/fathom/tree/main/brand). With both checkouts side by side, run `node brand/sync.mjs site` from `fathom/` to compare. Add `--write` to sync approved changes, then review the site diff. Fonts are bundled locally from Fontsource under the SIL Open Font License. The dusk illustration is separate from the vector identity.

## License

The source is under the GNU General Public License, version 2 or later: [LICENSE](LICENSE). [NOTICE.md](NOTICE.md) has the copyright notice and the parts under other licenses.
