# @fathom/map

[Planned map layers and interactions](../../docs/map-coverage.md) · [Suite operating coverage](../../docs/roadmap.md#operating-coverage)

FathomMap for the suite ([fathom#27](https://github.com/fathomradio/fathom/issues/27)). This first part supplies geometry and the station list. A rendered base map and overlays come later.

Everything works offline. Nothing in the package downloads, sends coordinates, needs an account, tunes a radio or keys a transmitter.

## Entry points

| Import | Contents | DOM |
| --- | --- | --- |
| `@fathom/map/geo` | Maidenhead parsing and encoding (2 to 8 characters), range, short and long path bearings, great-circle polylines split at the antimeridian, destination point, subsolar point, sun elevation, daylight test and terminator | No |
| `@fathom/map/stations` | The `MapObservation` input, location resolution, station rows, formatting and list keyboard movement | No |
| `@fathom/map` | All of the above and the `StationList` React component | Yes |

Headless processes such as station services import the first two entries.

## Rules

- **Location.** A valid reported coordinate is a point. A locator is an area drawn as its cell. A callsign or prefix never locates a station. Invalid input stays in the list as `unknown`.
- **Time.** Observation times are UTC: a `Date`, epoch milliseconds, or ISO 8601 with `Z` or an offset. A string without a zone is treated as unreadable rather than as local time. The caller supplies `now`.
- **Rows.** There is one row per layer and source ID, keeping the newest report. Located rows sort nearest first. Unknown locations follow, sorted by label.
- **Bearings.** These are degrees true, measured on a sphere with a mean radius of 6371.0088 km. Coincident points, antipodes and an origin on a pole return no bearing, with a reason.
- **Greyline.** The sun position uses the Astronomical Almanac low-precision formula, accurate to about 0.01° for 1950–2050. `isDaylight` works in polar day and night. `terminator` is correct at the equinoxes.
- **Selection.** `StationList` reports a selection and nothing else. Tuning and opening a log draft are separate, explicit actions in the app.
- **Accessibility.** The list is a `listbox`. Arrow keys, Home, End, Page Up and Page Down move between rows. Enter or Space selects a row. Each row has a spoken label that includes freshness, prediction and unknown location, so colour is never the only cue.

## Checks

```bash
npm run test -w @fathom/map
npm run typecheck
npm run build
```

Fixtures use the suite's fictional calls and grid `FN31`. Tests also use plain coordinates and the corner cells `AA00aa`, `RR99xx` and `JJ00aa`.
