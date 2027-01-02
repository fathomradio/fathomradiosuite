# Fathom identity

![Fathom mark](mark.svg)

The three amber shapes form an F. Use the mark on dark backgrounds and the rounded favicon on variable backgrounds. Keep a quarter of the mark width clear on all sides. At less than 120 px wide use the mark alone. Preserve aspect ratios.

- Use radio.svg on the website masthead. Use radio-on-light.svg on light backgrounds.
- The six application wordmarks have a built-in navy backing for documentation on either theme. Use the matching 48-unit line icons in apps/ for navigation.
- The palette uses amber #F0A202, navy #080F18 and white #F3F7FA. The lettering uses outlined IBM Plex Sans Bold and Medium. Keep OFL.txt with copies. No installed fonts, scripts, remote references or raster layers are required.

## Copies

The apps use the files here. The website has copies in `website/public/brand`. Compare them with `node brand/sync.mjs` and write them with `node brand/sync.mjs --write`. When favicon.svg changes, run the Tauri 2 CLI from apps/fathomcw with
`tauri icon web/public/favicon.svg --output src-tauri/icons`.
Keep the tracked desktop sizes and formats. Mobile outputs are unnecessary for desktop packaging.
