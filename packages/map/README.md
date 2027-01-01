# @fathom/map

[Planned map layers and interactions](../../docs/map-coverage.md) · [Suite operating coverage](../../docs/roadmap.md#operating-coverage)

FathomMap for the suite ([fathom#27](https://github.com/fathomradio/fathom/issues/27)). It supplies geometry, projections, a bundled coastline base layer, an SVG map view and the station list. Opt-in overlays come later.

Everything works offline. Nothing in the package downloads, sends coordinates, needs an account, tunes a radio or keys a transmitter.

## Entry points

| Import | Contents | DOM |
| --- | --- | --- |
| `@fathom/map/geo` | Maidenhead parsing and encoding (2 to 8 characters), range, short and long path bearings, great-circle polylines split at the antimeridian, destination point, subsolar point, sun elevation, daylight test and terminator | No |
| `@fathom/map/cells` | Grid cell status: log (worked, confirmed) and live traffic (own, directed CQ, CQ, DX, conversation) per field, square or subsquare, split cells, live fading, paint styles, cell inspection and spoken descriptions | No |
| `@fathom/map/coastline` | Natural Earth 1:110m coastlines bundled as polylines (about 37 kB), with attribution text | No |
| `@fathom/map/display` | What the map draws besides stations, as one stored value: each kind of line with its color, strength and width, range rings, night shading, grid labels, sun, moon and grid cells, with tolerant parsing. Grid labels and the part of the world in view | No |
| `@fathom/map/beacons` | The NCDXF/IARU beacons with their published locators, whose turn it is on each band by the computer's clock, and marks for them. Nothing is received | No |
| `@fathom/map/overlays` | Overlay catalogue (worked, DX spots, APRS, satellite, SDR, parks, summits), per-layer visibility, age and count limits, tolerant settings parsing, and conversion of station `spot` and `qso_logged` events to observations | No |
| `@fathom/map/counties` | The 3,072 US counties that awards count, with outlines good to a few kilometers, and one key for each way a log spells a county. About 330 kB (132 kB compressed), so import it only when counties are shown | No |
| `@fathom/map/groups` | Markers that lie on each other, joined within one entity, with the highest rank on top | No |
| `@fathom/map/paths` | Lines between stations that call the operator, call each other or are heard, each with a place at both ends | No |
| `@fathom/map/pins` | Pin colors by overlay, amateur band or kind of mode, band lookup from a frequency, and square outlines around points | No |
| `@fathom/map/places` | Bundled outlines of countries, of states and provinces in the United States, Canada and Australia, and of time zones, what is at a position, and its local time | No |
| `@fathom/map/directed` | The continent, state or province a directed CQ calls, with its outline, and the land of a DXCC entity by its name | No |
| `@fathom/map/projection` | Mercator and home-centred azimuthal equidistant projection with inverse, line splitting at the map edge and antipode, graticule, major parallels, Maidenhead field and square lines, range rings and night shading by twilight level | No |
| `@fathom/map/stations` | The `MapObservation` input, location resolution, station rows, formatting and list keyboard movement | No |
| `@fathom/map/sun` | Sunrise, sunset and civil, nautical and astronomical twilight for a position and UTC date, with polar day and night reported as states. Upcoming greyline windows between two positions, with the dawn or dusk phase at each end. Text helpers for both | No |
| `@fathom/map/view` | Zoom and pan state, keyboard moves, and six saved views with tolerant parsing of stored JSON | No |
| `@fathom/map` | All of the above, the `MapView` SVG component, the `OverlayPanel` toggles, the `DisplayPanel` controls, the `StationList` React component and the `SunCard` and `CellCard` inspection cards | Yes |

Headless processes such as station services import the entries marked No.

## Rules

- **Location.** A valid reported coordinate is a point. A locator is an area drawn as its cell. A callsign or prefix never locates a station. Invalid input stays in the list as `unknown`.
- **Time.** Observation times are UTC: a `Date`, epoch milliseconds, or ISO 8601 with `Z` or an offset. A string without a zone is treated as unreadable rather than as local time. The caller supplies `now`.
- **Rows.** There is one row per layer and source ID, keeping the newest report. Located rows sort nearest first. Unknown locations follow, sorted by label.
- **Bearings.** These are degrees true, measured on a sphere with a mean radius of 6371.0088 km. Coincident points, antipodes and an origin on a pole return no bearing, with a reason.
- **Greyline.** The sun position uses the Astronomical Almanac low-precision formula, accurate to about 0.01° for 1950–2050. `isDaylight` works in polar day and night. `terminator` is correct at the equinoxes.
- **Projection.** Mercator spans −1 to 1 on both axes, clipped at ±85.0511°. The azimuthal view is a unit disk centred on home; distance from the centre is range and the angle is the bearing, so the antipode is the rim and has no single point. From a pole, longitude sets the angle.
- **Night.** `nightShade` samples sun elevation on a grid and returns runs at civil (0°), nautical (−6°), astronomical (−12°) and full night (−18°). Each cell is tested on its own, so polar day and night need no special case.
- **Night on the map.** `darkPath` draws the exact edge of the dark as one shape for each depth, smooth at any zoom, also in polar day and night. Shading can start at the horizon or at the end of civil, nautical or astronomical twilight, with a chosen strength.
- **Display.** Give `MapView` a `display` and let `DisplayPanel` change it. The map follows at once, and the app stores it. Close in, from 8 times zoom, squares such as `FN31` are drawn and can be named. Farther out it is fields such as `FN`. A stored color is only taken as `#rrggbb`.
- **Map view.** `MapView` draws the graticule, Maidenhead fields, night shading, range rings, pins for points, outlines for locator cells, and the great-circle path from home to the selected row. The caption shows the cursor coordinates, locator, range and bearing. Its base layer is the bundled coastline and it fetches nothing. The SVG is labelled as an image. `StationList` is the keyboard view of the same rows.
- **Navigation.** The map takes focus. Arrow keys pan by a fifth of the view, + and − zoom by two, and 0 shows the whole map. With `layers`, the keys 1 to 9 turn layers of the app on and off. The wheel zooms about the cursor without scrolling the page. Zoom runs from 1 to 512, about 80 km across, and the view stays inside the map. Pass `view` and `onViewChange` to control it. `fitView` gives the closest view that holds a set of positions. Up to six saved views store the projection, zoom and centre. Unreadable stored views become empty slots.
- **Overlays.** Every overlay starts hidden. `applyOverlays` keeps visible layers only, drops items past the layer's age limit, and keeps the newest `maxCount`. An item with an unreadable time is kept unless its layer has an age limit. `observationFromEvent` turns a station `spot` into the `spots` layer and `qso_logged` into `worked`, located only by grid. A 1.3 `map_observation` keeps its layer, reported position or locator, prediction flag and source, and the row description names the source. Events from 1.0 and 1.1 peers get a derived ID. Parks and summits need an installed list with a documented license; `OverlayPanel` says so when they are turned on with no data. Stored settings that cannot be read fall back to all overlays off.
- **Cells.** `buildCells` groups observations into fields, squares or subsquares (2, 4 or 6 characters, default 4). Log status comes from the log layers (default `worked`): `confirmed` when the observation says so, otherwise `worked`. Live status comes only from an observation's `traffic` field, so plain spots and APRS stay off the cell layer. The modes are `log`, `live` and `combined`. Each layer and source ID counts once, using its newest report. Live status takes the highest of own, directed CQ, CQ, DX and conversation. It needs a readable time within the horizon (default 15 minutes) and fades linearly to `minFade` there. A cell with both statuses is split: log in the lower-left half, live in the upper-right. A locator coarser than the grid stays at its own size and is never made more precise. A point lands in the cell that contains it. The home cell is outlined. Fill and grid line opacity are separate settings in `CellStyle`.
- **Inspection.** Clicking the map calls `onInspectCell` with the locator under the cursor, but not at the end of a drag. `inspectCell` works for empty cells too. It reports bounds, centre, range and bearing from home, both statuses and the stations, newest first. `CellCard` shows these as selectable text. Lookup and detach are buttons the app wires up, and the card never fetches anything. Each cell has a spoken title from `describeCell`, so colour is never the only cue.
- **Places.** `placeAt` gives the country, the state or province in the United States, Canada and Australia, and whose clock counts at a position. Give `CellCard` a `now` to show them. The time follows the outline of the time zone, which reaches some 22 km off a coast, and the card names a place in the same country that keeps it. The outlines are good to a few kilometres. Farther out at sea it is ship's time by longitude. The outlines come from OpenStreetMap, so show `TIMEZONES_ATTRIBUTION` wherever you show a time from `placeAt`. `CellCard` does, and so does the caption of a map that draws the borders. Summer time follows the rules in the browser. A country is not a DXCC entity, and a call never gives a place.
- **Regions.** `regions` paints states or countries in colors the app chooses, under the cells, and the title says the status in words. A region that the edge of the map cuts is not filled. Borders of countries, of states and of time zones are three more kinds of line, off at first.
- **Directed CQs.** `directedArea("EU")` gives the area a CQ is for, and `areas` outlines it. It takes the seven continents, `USA`, and states and provinces of two letters. `DX` and prefixes are no area. Continents are whole countries as Natural Earth has them, except that Russia is cut by a straight line near the Urals, and French Guiana and Hawaii count where they lie; an award or contest can differ. The outline says whom the CQ is for, never where a station is.
- **Entities.** `entityArea("Japan")` outlines a DXCC entity for a station without a grid, where the bundled outlines have it by itself. Label it as what the call stands for, not as a place. Corsica, Sardinia, Crete, Svalbard, Alaska and others are left out of their country.
- **Street map.** `useStreetMap` gives `MapView` a `backdrop` of streets, borders, water and names, drawn from vector tiles in the OpenMapTiles schema. The app brings each tile with its `load`, so the package still asks nobody. Keep it off until the operator turns it on, and say where the tiles come from. `StreetPanel` chooses among eight styles, a style for the night at home, brightness and names. A coarser tile stands in until a finer one comes, and the bundled coast shows where there is none. It reaches level 11, main roads and towns. The caption has the credit that the licenses ask for. An azimuthal map has no street map. `tilesOfBox` lists the tiles of an area, for an app that keeps them.
- **Selection.** `MapView` and `StationList` report a selection and nothing else. Tuning and opening a log draft are separate, explicit actions in the app.
- **Controls over the map.** `MapControls` holds a `DisplayPanel` or other controls over the map and lets the map show through, as much as the operator likes. Escape closes it.
- **Pins.** `DisplayPanel` colors pins by kind, band or mode, with each color changeable, and can outline the grid square around a reported point. A pin whose band or mode is unknown is gray. Set `estimated` on an item whose position was not reported but came from a lookup or the log: it is drawn dashed and named an estimate. `picture` draws an icon in place of a dot. The bundled coastline is coarse, so a close view shows positions more exactly than the coast.
- **Hover.** `onHoverCell` gives the locator under a mouse that rests for 0.3 seconds. The click gives the same, so nothing needs a mouse.
- **Traffic paths.** With `display`, the map draws a line from each station that calls the operator, between stations that call each other, and from each station heard. Give an observation `traffic` and `calling`. Only places heard now are used: a call or a log contact gives none. A line with an estimated end is always dotted. Each kind has its own color, width, dashes and movement, and an arrowhead at the listener. With reduced motion the dashes stand still.
- **Markers on each other.** `rank` puts one marker over others. With `groupBy`, those of one entity that lie on each other are drawn as one with their number, and `onGroup` gets all of them when it is chosen. The chosen station is always drawn. `style.ring` marks a station the radio is on, and `style.hollow` one that is worked already.
- **An app's own items.** An app can set `text`, drawn beside the marker, and `style`: color, opacity, line width, dashes, an arrowhead and marker size. An item with a `path` and no position is a line without a marker. Neither field is read from the station, so another app cannot restyle the map. `onHover` reports the marker under a mouse, pen or finger, and an app that uses it needs another way to the same facts for the keyboard.
- **Accessibility.** The list is a `listbox`. Arrow keys, Home, End, Page Up and Page Down move between rows. Enter or Space selects a row. Each row has a spoken label that includes freshness, prediction and unknown location, so colour is never the only cue.

## Data

The coastline comes from [Natural Earth](https://www.naturalearthdata.com/), which is public domain. `data/build-coastline.py` regenerates `src/coastline-data.ts` from `ne_110m_coastline.geojson` and records the source commit in the file header. The map shows the attribution in its caption.

Countries (1:110m) and states and provinces (1:50m) come from Natural Earth too, and the list of places with their time zones from the [tz database](https://www.iana.org/time-zones). Both are public domain. `data/build-places.py` regenerates `src/places-data.ts` and records both source commits.

The outlines of time zones come from [OpenStreetMap](https://www.openstreetmap.org/copyright), by way of [timezone-boundary-builder](https://github.com/evansiroky/timezone-boundary-builder) and the npm package geo-tz. They are under the Open Database License, not the GPL: read [data/timezones-NOTICE.md](data/timezones-NOTICE.md) before you copy or change them. `data/unpack-geo-tz.mjs` and then `data/build-timezones.py` regenerate `src/timezones-data.ts` (about 215 kB, 76 kB compressed). Countries change their clocks several times a year, so renew it when a new geo-tz comes out.

US counties come from the 1:20,000,000 cartographic boundary file of the [US Census Bureau](https://www.census.gov/geographies/mapping-files/time-series/geo/cartographic-boundary.html), a work of the US government in the public domain. It is the file of 2021, the last with the eight counties of Connecticut that awards count. `data/build-counties.py` regenerates `src/counties-data.ts`. Alaska, the independent cities other than Carson City, and the territories have none.

## Checks

```bash
npm run test -w @fathom/map
npm run typecheck
npm run build
```

Fixtures use the suite's fictional calls and grid `FN31`. Tests also use plain coordinates and the corner cells `AA00aa`, `RR99xx` and `JJ00aa`.
