# Fathom Radio

Public site for https://www.fathomradio.com. React and TypeScript run through Vite. The build renders the homepage to static HTML before hydration. The UTC clock uses the visitor's device. The illustrated dial does not report live activity.

## Local checks

Use Node 24 and npm. Run `npm ci` and `npm run dev` for development. Run `npm run build && npm test` to type-check, render and verify the production output. Use `npm run preview` to inspect it locally. Pages applies public/_headers at deployment.

## Cloudflare Pages

Connect the repository after merge, select main and use the repository root. Set the build command to `npm run build && npm test` and output directory to `dist`. The .node-version file selects Node 24. No secrets, functions or API tokens are required. Assign www.fathomradio.com and verify the homepage, 404 status and response headers on the deployed domain.

## Publishing

Treat all files in public and all client code as public. Keep releases in src/software.ts empty until downloads are public. Verify the tag page and assets signed out, then add one entry per released app with its id, display version and exact tag. Check the development label and descriptions at launch. Never expose a private token in Vite variables.

The SVGs in public/brand are copies from the shared fathom repository. Run `node brand/sync.mjs --write site` there with both checkouts side by side. Fonts are bundled locally from Fontsource under the SIL Open Font License. The dusk illustration is separate from the vector identity.
