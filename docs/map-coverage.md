# Map and propagation coverage

[Roadmap](roadmap.md) · [Suite index](https://github.com/fathomradio/fathom/issues/26) · [What was built](https://github.com/fathomradio/fathom/issues/27) · [Sunrise, twilight and greyline windows](https://github.com/fathomradio/fathom/issues/65)

The existing [map package](../packages/map/README.md) supplies geometry and an accessible station list. Finish the renderer, layer behavior, reports and display controls here. Logger owns award decisions. Digital and CW own decoded evidence. FathomMap never opens a network connection or moves equipment.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

Decided on 2026-12-24: layers use public domain data only, such as the US Census Bureau and NOAA. A layer without such a source stays out. Decided on 2027-01-01: street maps and time zone borders are the exception, and may come from OpenStreetMap data with its credit on the map.

## Where the open rows stand

Sorted on 2027-01-01. The rows below have the details.

| State | Rows | Count |
| --- | --- | ---: |
| Done | M002, M006, M007, M009, M010, M011, M012, M021, M022, M025, M029, M030 | 12 |
| Built, waits for a check with real equipment or services ([#7](https://github.com/fathomradio/fathom/issues/7)) | M001, M004, M005, M013, M015, M017, M018, M019, M020, M023, M024, M027, M028, M008 | 14 |
| To build | none | 0 |
| Waits for a document, data, a license or a decision | M003, M014, M026 | 3 |
| Decided against for now | M016 | 1 |

**Built**

- M008: nothing is left to build. It offers 19 choices and not the 35 of the row, because more would only be other colors of the same data. Look at it in the installed app.

**Waits for a document**

- M003, M014, M026: outlines of entities, propagation layers and band conditions from a public domain source.

**Decided against for now**

- M016: CQ and ITU zones, decided on 2027-01-01. Outlines under the MIT license exist, but they do not say what they were drawn from. The rest of the row is built.

## Geography and map navigation

- [ ] **M001** Show historical contacts, live traffic and a combined map. Distinguish home, CQ, directed CQ, DX calls, other conversations, own traffic, worked and confirmed cells. Progress: the map package colors cells by the log, by live traffic or by both, with home, own traffic, directed CQ, CQ, DX calls, conversations, worked and confirmed told apart in color and in words. FathomLogger offers the three. FathomLogger is where the log and the live traffic meet, so the view is there. Open: a check with real traffic (#7).
- [x] **M002** Split a cell diagonally when log and live status coexist. Fade live cells by configurable age and adjust fill and grid opacity independently.
- [ ] **M003** Inspect a populated cell by hover or click, detach the card, select text and look up its calls. Inspect an empty cell for locator, coordinates, distance, bearing, entities and states. Progress: a click inspects any cell, empty or not, with selectable text, lookup, distance and bearing (Logger). Hover shows a card, and it can be detached. The card gives the country, and in the United States, Canada and Australia the state or province (FathomLogger, FathomDigital). Open: entities, whose outlines have no public domain source.
- [ ] **M004** Render band-colored pins with selectable locator precision. Mark lookup-derived positions as estimates and preserve the reported grid separately. Progress: the map package colors pins by band and outlines their square at the chosen size, in both apps. A spot placed by an earlier contact is drawn dashed and called an estimate. So is one placed at the home of a callsign lookup that was already made, never for a portable call. Open: a check with real traffic (#7).
- [ ] **M005** Fit the view to incoming calls and outline directed CQ regions. Offer labeled entity-level context for missing grids without fabricating a station coordinate. Progress: **Fit** shows the stations heard or calling. The map package outlines the continent, state or province a directed CQ is for, and the entity of a station without a grid, labeled as what the call stands for. FathomLogger shows both. Open: a check with real traffic (#7).
- [x] **M006** Draw separate own, third-party and reception paths. Adjust line style and direction animation, including a static reduced-motion view.
- [x] **M007** Switch between Mercator and a home-centered azimuthal equidistant projection. Validate bearing, poles, date line and antipodal behavior.
- [ ] **M008** Offer more than 35 licensed street, terrain, ocean, imagery, dark and light choices. Include offline maps, attribution, brightness, background and automatic night switching. Progress: street maps in eight light and dark styles, with brightness, names, another style while the sun is down at home, and credit to OpenStreetMap on the map. They are off until turned on. FathomLogger gets them from OpenFreeMap and keeps chosen areas for use offline. The street maps are for Mercator maps only, with main roads and not every street. Nine light and dark styles show the heights of land and the depth of the sea from NOAA's ETOPO 2022, and two show NASA's Blue Marble picture from space. These come with the app and need no network. Open: a look in the installed app (#7).
- [x] **M009** Render adjustable night shading at horizon, civil, nautical and astronomical thresholds.
- [x] **M010** Draw configurable range rings, major parallels and meridians and labeled Maidenhead lines with independent styling.
- [x] **M011** Inspect time-zone boundaries, UTC offsets and the local date and time at a point. Progress: the map package gives the date, time and offset at any cell, from the public domain tz database and the outline of the zone, and ship's time at sea. FathomLogger and FathomDigital show it. The borders of the time zones in use in 2026 can be drawn, and the local time follows them. They come from OpenStreetMap data, with its credit.
- [x] **M012** Plot the sublunar point. Show lunar azimuth and elevation from home with below-horizon and low-elevation warnings.
- [ ] **M013** Overlay US weather radar with ten-minute refresh, timestamp and stale-state handling. Progress: FathomLogger draws rain in three strengths from NOAA's radar mosaic, only when turned on. It asks every ten minutes, gives the time of the picture, warns after 15 minutes and takes the rain off the map after 30. It covers the 48 contiguous states, not Alaska, Hawaii or the territories. Read with real pictures from NOAA. Open: a check in the installed app (#7).
- [ ] **M014** Cycle or directly select MUF, NVIS critical frequency, sporadic E, aurora probability, VHF ducting and 6 m Es layers. Include legends, opacity and an eleven-hour Es time offset either way. Progress: FathomLogger draws the aurora over the map in three levels with a legend, from NOAA's forecast and only when turned on, as faint or strong as the operator likes. It draws the highest usable frequency over 3000 km or straight up (NVIS), worked out from NOAA's GloTEC model of the present state, with a legend by band. Open: sporadic E and VHF ducting, which need a public domain source, and the time offset.
- [ ] **M015** Display who heard the operator as individual reports or a heat map. Show observer, signal, time, path, total and an editable age horizon. Overlay or replace cells. Progress: FathomLogger shows both from the PSK Reporter reports that it keeps, for one band or all and up to 24 hours back, with the total, over the cells. Tested with made-up reports. The heat map can take the place of the cells. Open: real reports on the map (#7).
- [ ] **M016** Color CQ and ITU zones, continents, US states and counties, DXCC, contiguous US grids and Canadian provinces by needed, worked or confirmed. Inspect band and mode breakdowns and retain other overlays on request. Progress: the map package paints states and provinces in any color. FathomLogger colors both by needed, worked or confirmed, on one band or mode or on all, with the counts and the bands of a state. It colors DXCC entities, continents and contiguous US grids the same way. US counties are colored from outlines of the Census Bureau, without Alaska, which has none that awards count. Decided on 2027-01-01: CQ and ITU zones are left out, as they have no public domain outlines.
- [ ] **M017** Rank summit, park and DX markers in that order. Indicate radio match, worked status and active target, group overlapping markers by entity and expand all members. Progress: the map package ranks and joins markers of one entity and opens all members, and can ring or hollow a marker. FathomLogger uses it. Open: real spots (#7).
- [ ] **M018** Filter participating spotter flags by band and mode. Reveal locator, range, bearing and contact status and open a lookup. Progress: FathomLogger shows the stations that heard the operator or the station of a selected spot, with grid, range, bearing, signal, band, mode and time, by the band and modes that are chosen for the whole map. A selected mark looks up its call in the log. Open: a check with a live service.
- [ ] **M019** Render APRS symbols for stations and named objects with an adjustable age limit, count and restart persistence for 24 hours. Progress: FathomDigital draws a picture for the symbols of stations and named objects, lists what each stands for, has an age limit, and keeps the last 24 hours across a restart. Every symbol that the published reference names has a picture, which a test checks, and any other is a plain mark. Open: a check with real traffic (#7).
- [ ] **M020** Inspect packet path, counts, status, course, speed, altitude, telemetry and last heard. Display wind, gusts, temperature, pressure, humidity, precipitation and equipment in weather cards. Progress: FathomDigital shows status, course, speed, altitude, telemetry, last heard and a weather card for each packet station, with the path it took and its equipment. Open: real packets off the air.
- [x] **M021** Show cursor coordinates, six-character locator, distance and bearing. Recenter, zoom, pan and save and recall six independent map views.
- [x] **M022** Submit an explicit pointing request for a map position to the station owner. Selection alone must never move equipment. The station owner answers it on the station panel.
- [ ] **M023** Share auto, specific and mixed band and mode filters, phone and digital groups, propagation, live versus historical data and award scope across map, statistics and markers. Progress: FathomLogger has one choice of band, any mix of CW, Phone and Digital, and age of contacts for contacts, spots, paths, cells, counts, who heard you and award colors. The band can follow the radio. It also marks the NCDXF/IARU beacons and whose turn it is on that band. Open: a check with real traffic (#7).
- [ ] **M024** Offer a seasonal December countdown, local departure time, moving gift route, next stop, total, recentering, stop geography and holiday greeting. Progress: FathomLogger offers it in December, off until turned on, with a stop in each country at its midnight of the sun. Tested with the clock set before, during and after it. Open: Safari, Firefox, Windows and macOS.
- [x] **M025** Edit grid-state, band, mode, path and overlay colors, preview changes through translucent controls and restore defaults. Progress: line, night, cell, band, mode, path and overlay colors can be edited with each change shown at once, and restored, in FathomLogger and FathomDigital. The map package has a see-through panel for these controls that lies over the map. Both apps can put the controls over the map.

## Propagation and local context

- [ ] **M026** Show current solar flux, sunspots, A and K indices, band conditions, solar imagery with half-hour refresh and a changing Kp indicator with storm warning above five. Progress: FathomLogger shows solar flux, sunspots, the A index and the latest three-hour Kp from NOAA below the map, warns from Kp 5 or on NOAA's storm scales, gives the storms forecast for the next days and says how old the answer is. It is off until turned on and asks every half hour. The newest picture of the sun is shown the same way, at one of six wavelengths, when it is turned on. Open: band conditions, which need a public domain source.
- [ ] **M027** Merge authorized reciprocal spot reports and local observations. Identify the reporting network and distinguish operator-shared, observed and inferred positions. Support opt-in participation with revocation. Progress: FathomLogger shows spots heard here, spots of the networks and the reports of who heard you on one map. Each mark names the networks that reported it, and says whether its grid was heard on the air here, passed on by others, or taken from a park, the log or a callsign lookup, the last two as estimates. FathomCW reports what it hears to PSK Reporter only when that is turned on, and stops when it is turned off. Open: a check with real traffic (#7).
- [ ] **M028** Show grid labels, contents, contributing stations and exact precision. Toggle cell width for pins, reset to north and home, and distinguish mobile objects from fixed observations. Progress: grid labels, contents and contributing stations are shown, with exact precision in the row. The square around a point can be outlined. The map always has north up, and 0 shows all of it. A moving station has its track. FathomLogger and FathomDigital use it. Open: a check with real stations (#7).
- [x] **M029** Show sunrise, sunset and civil, nautical and astronomical twilight times for a position and UTC date. Compute them locally. Handle polar day and polar night explicitly. Keep the values available to headless clients. Opening the map must not require a network.
- [x] **M030** Show upcoming greyline windows between two positions: the times when both ends are near the terminator, looking ahead a configurable number of days. Compute them locally. Opening the map must not require a network.

## Acceptance exercise

Load live, worked and confirmed observations in the same cell, one near the date line and one with no position. Filter by band, switch projection and toggle overlays offline. Compare each visible item with the keyboard list. Check that a missing locator stays unknown and a stale forecast is labeled.
