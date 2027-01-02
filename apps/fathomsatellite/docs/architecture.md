# FathomSatellite architecture

FathomSatellite owns orbital predictions and pass operation. A portable operator can plan from saved data without connecting to a station. The preview accepts a supplied visibility interval and radial speed. Pass prediction imports elements from the operator's files or from downloads the operator asked for, and propagates them offline.

## Implemented boundary

```text
preview arguments -> fathomsatellite-cli -> fathomsatellite-core -> text
                                            Pass and Phase
                                            next_pass
                                            downlink_hz
```

The CLI parses signed Unix seconds in UTC, unsigned carrier Hz and signed radial speed in whole metres per second. The library has no I/O or system clock. Pass intervals include acquisition and exclude loss of signal. The selector skips ended passes and returns the earliest acquisition still relevant, with earlier loss breaking ties. An empty schedule returns no pass. Visibility describes the supplied interval only.

Positive range rate means increasing distance. The preview computes the first-order received carrier as nominal Hz times (1 − range rate / 299792458), rounded to the nearest Hz. Integer intermediates prevent rounding at intermediate steps. The 12 km/s bound limits the preview to Earth satellite examples. The calculation excludes transponder translation, station calibration and relativistic effects. It must never be used as an uplink command.

## Pass prediction

```text
TLE or OMM text -> import_elements -> ElementSet (source, import time, epoch)
                                                   |
Observer (WGS84, mask) + UTC window -> Predictor::passes -> PassSearch (passes, warnings)
```

- **Import.** TLE checksums are verified and OMM uses the CCSDS keys, as JSON or as CSV. `import_elements` tells the forms apart by how the text begins, and also reads a JSON list of TLE sets. A bad record is reported with its line or record number, and the remaining records are kept. Each set records the operator's source label and the caller-supplied import time. Each set also keeps a SHA-256 digest of its normalized record, which ignores the label and import time, so a store can recognize a repeated set. TLE and OMM records are normalized separately (see `ContentDigest`), so the same orbit in both formats has two digests.
- **Propagation.** The [`sgp4`](https://crates.io/crates/sgp4) crate (MIT) runs in AFSPC compatibility mode with WGS72 constants. Published mean elements are fitted with that model. Output is TEME in km and km/s. Tests run every published verification case from Vallado et al., "Revisiting Spacetrack Report #3" (AIAA 2006-6753), and match to 1 cm. One case differs between the two SGP4 modes and is compared with the reference C++ code in AFSPC mode. Pass times agree with Skyfield within 0.2 s for LEO and Molniya orbits. The [reference data](../crates/fathomsatellite-core/tests/data/README.md) lists sources. A propagation failure is an error and never falls back to an earlier position.
- **Frames.** TEME is rotated to Earth-fixed coordinates with the IAU 1982 GMST, tested against Vallado's example 3-5. The rotation also corrects velocity for Earth's rotation. Polar motion and UT1−UTC are ignored. The observer is WGS84 geodetic. Range rate is positive when the satellite recedes.
- **Search.** Elevation is sampled every 20 s, and mask crossings are refined by bisection to 10 ms. The peak is found by golden-section search. Local maxima just below the mask are checked again, so a grazing pass between samples is still found. A pass already above the mask when the window opens is `AlreadyVisible`. A pass still above it when the window closes is `StillVisible`. An empty result means no pass.
- **Warnings.** Elements up to 3 days old are fresh, 3 to 14 days are aging, and older sets are stale. An epoch more than a day in the future is flagged, because it suggests a wrong clock or wrong data. An unknown clock, or one less accurate than 1 s, is flagged too.
- **Tracks and alerts.** `Predictor::ground_track` gives the WGS84 point below the satellite at fixed steps. `split_at_antimeridian` cuts lines where they cross ±180°, interpolating the crossing latitude. `Footprint` is the area that sees the satellite above a mask, on a sphere of mean Earth radius, and says when it covers a pole. `AlertBook` keeps one AOS and one LOS alert per pass, keyed by the caller's observer label, catalog ID and kind, never by coordinates. A repeated search adds nothing. New elements move a pass's alerts or withdraw them when the pass is gone. `PassWatch` is for a program that keeps running: given the time, it returns the alerts that have fallen due. It searches 12 hours either side of now every 10 minutes, so a pass is judged by its true peak even when the watch starts halfway through it. Each pass gives one alert of each kind, also when new elements move it by up to 5 minutes or the clock is corrected, and an alert more than a minute late for the end of a pass is dropped. Map display is in the app view.
- **App view.** `fathomsatellite-web` is the same library built for WebAssembly, with JSON in and out. `Catalog` holds the imported elements and gives the passes of one satellite, each with its sky path and ground track, and a satellite's position at one time. The page in `web/` searches satellites a little at a time, from two hours back so a pass under way keeps its true rise, and again every half hour. `web/passes.ts` decides what to list, say and draw, without the DOM or a clock. Elements, grid and settings stay in the browser's storage, and the built page's content policy allows no other host. It gets downloads from the program that serves it, described next.

## Downloads

```text
site --https--> Https -> Store (rules, last good file) -> Keeper (one thread) -> App (loopback) -> page
                         downloads.json, <feed>.txt       watched local files
```

`fathomsatellite-fetch` is the only crate that uses the network. The page cannot, and the core has no I/O.

- **When.** Nothing is asked for until the operator presses a button, runs `fetch`, adds an address or turns on daily refresh. Automatic requests are a day apart. No feed is asked for within 2 hours of an answer, whoever asks and also after a restart, because the time is written down before the request is made. Any answer but a good file, "not changed" included as good, halts the site: no feed of that host is asked for automatically until the operator asks and it works. When no site was reached at all, the next automatic try is an hour later. **Work offline** holds all of it back at the store, so `fetch`, the page and the daily refresh obey the same switch, and announcements are refused rather than kept.
- **What is sent.** `Host`, `Accept`, `Accept-Encoding`, a fixed `User-Agent`, and `If-None-Match` and `If-Modified-Since` from the last answer. `Authorization` goes only to the address that the operator gave it for. Moves are reported and never followed. Only `https` is used, with the certificates the computer trusts, and at most 32 MB are read.
- **What is kept.** The last good file of each feed. A new one replaces it in one step, and only when it holds at least one record that can be used. `downloads.json` holds the settings, times, counts and logins, and only the operator's account can read it. One program uses a folder at a time.
- **The local page server.** It listens on 127.0.0.1 only and answers requests that name that address. A request from another page is refused by its `Origin`, and changes must be JSON from the page itself. It serves files from the page's folder only. Logins are never given to the page.
- **Merging.** For each satellite, elements marked by the operator come first, then the newest from any list, then the fallback list. The fallback is used only for satellites with an amateur transmitter and elements at most 30 days old, because it holds many others.
- **Transmitters.** `import_transmitters` keeps active entries with a believable frequency and sorts them into FM, linear, digital, SSTV and CW. They are nominal frequencies at the satellite. An uplink from this data is shown. It is used for the radio only when the operator turns that on for a pass and allows it at the station.

## Doppler and transponder preview

`Transponder::new(uplink, downlink)` describes a linear transponder: the uplink's low end comes down on the downlink's first frequency, so a downlink given high to low is inverting. Both passbands must have the same width. `downlink_for` and `uplink_for` map a frequency at the satellite across the passband, and are exact inverses.

`Predictor::doppler_preview` holds one downlink frequency fixed at the satellite. `doppler_preview_with` adds a `Strategy` and a `Calibration`. `Satellite` is the default described here. `HoldDownlink` keeps the ground downlink on the listening frequency and computes the satellite downlink that is heard there, then the uplink that feeds it. `HoldUplink` keeps the ground uplink on the frequency matching the listening frequency and follows it through the transponder to the ground. Each point carries the frequencies at the satellite as well as on the ground. A held frequency that drives the link outside the passband stops the preview with `LeavesPassband` and the time. `Calibration` holds the station's measured dial error per direction, dial minus true. It only shifts the dial figures (`downlink_dial_hz`, `uplink_dial_hz`); the true frequencies and the link are unchanged. It samples a time window with the same step and length limits as ground tracks. At each time it gives the elevation, the range rate, the downlink heard on the ground (`heard_hz`, frequency × (1 − v/c)) and the ground uplink that arrives on the matching uplink (`sent_hz`, frequency ÷ (1 − v/c)). Positive v is receding. Tests close the loop: what the station would send arrives on the chosen uplink, crosses the transponder, and comes down where the station listens. The model is first order and excludes relativistic terms. Station calibration enters only as the display offsets above. The 12 km/s bound still applies. These are display values. Nothing in the library tunes or keys a radio. An uplink figure needs the station owner's authorization before any equipment uses it.


## Rotator route planning

`plan_route` takes a pass's sky positions (`Predictor::sky_track`) and a `Rotator`: its mechanical azimuth range (which may run past 0–360° to place the stop or add an overlap), its elevation range (up to 180° for pointing past the zenith) and optional slew rates. It evaluates three routes: normal; flipped, every point as azimuth + 180° and 180° − elevation; and over the top, choosing per point the representation that keeps total movement least, which holds the azimuth through a near-overhead pass. Each route's azimuth is unwrapped into a continuous track and fitted to the mechanical range with the fewest whole-turn shifts, choosing at each shift the offset that keeps the longest run in range. The result reports each unwind (with its duration when the azimuth rate is known), azimuths no offset reaches, elevations out of range and moves faster than a given rate, each with its time. The route that loses pointing for the least time is kept, then the one with fewer issues, then the least movement. It is a preview: nothing in the library sends a rotator request, and a plan does not authorize motion.
## Planned data flow

| Component | Input and output | Failure behavior |
| --- | --- | --- |
| Element store | Import TLE or OMM locally. Index by catalog ID, epoch, provenance and content digest. Retain the last valid set. | Reject corrupt or inconsistent records. Mark stale epochs. Refresh only on request, or daily once the operator turns that on. |
| Propagator | Convert elements and UTC into position and velocity with a reviewed SGP4 implementation. Declare reference frame, units and time scale at every boundary. | Report unsupported elements and propagation errors. Never substitute a previous position silently. |
| Observer and pass planner | Use WGS84 latitude, longitude and height, horizon mask and observer velocity to derive azimuth, elevation, range and range rate. Refine threshold crossings and peak elevation. | Represent no pass, already visible and still visible at the end of the search separately. Recompute on observer or clock changes. |
| Views and alerts | Send timestamped ground tracks and footprints to FathomMap. Offer a keyboard-accessible UTC list, local-time display and alerts keyed by observer, catalog ID and pass. | Keep the list usable without map data. Invalidate obsolete alerts after element changes. Keep exact observer coordinates private. |
| Station adapter | Send reviewed tuning and rotor requests to the local station owner. Include pass ID, timestamp, expiration and equipment profile. | Require compatible versions, current telemetry and positive authorization. Drop pending actions on disconnect. |
| Logger adapter | Offer a reviewed satellite QSO with stable ID, UTC, satellite, mode, frequency pair, station and grids. | Retain a pending handoff until acknowledged. Retry a contact idempotently. Never replay a radio request. |

## Equipment control

Start with a recorded pass and a simulated rotator. Progress from preview to explicitly armed receive tracking. A later duplex profile must describe uplink and downlink bands, inversion, transponder offsets, tuning step and receiver isolation. FathomSDR can supply a receive stream. FathomCW and FathomDigital retain their decoders. Reuse the shared station API, theme, UI and map at tested foundation revisions.

The station owner checks antenna sharing, slew limits, cable wrap, end stops and lease expiration. A pass alert, approaching acquisition or clicking a map marker cannot authorize motion or transmission. Clock jumps, stale elements, owner loss, local stop and pass end invalidate armed actions. Stop motion safely, release the lease and require fresh approval. Test all transitions against a fake station before connecting equipment.

## Receive tracking

`ReceiveTracker` turns a prediction into receive-only requests for the station owner: `Point` the antenna and `TuneReceiver` to the predicted downlink (`heard_hz`), then `Stop` and `Release` the lease. It never asks for an uplink or transmission. It holds no clock or connection. On every `tick`, the caller passes UTC, a monotonic clock, the clock's known uncertainty, whether the owner is connected, and the time of the rotator's last position report.

The uplink is not part of `ReceiveTracker`. `Uplink` in `fathomsatellite-station` takes the published uplink of the transmitter that the operator chose, maps the place they listen to through the transponder, and corrects it for the way up (`sent_hz`). A predicted downlink is never sent back up. It goes to the station as part of the same lease, which has its own range for it that the operator allows. Only the station sets it, by split, and nothing here can key.

| Step | Rule |
| --- | --- |
| Arm | Needs an operator `Approval` for this satellite's pass that has not armed before, a `Lease` lasting past LOS, elements neither stale nor future-dated, a clock uncertainty known and within the limit (1 s by default), and the owner connected. A refusal changes nothing. |
| Wait | Nothing is requested before AOS. The station is still watched, so a loss while armed stops it too. |
| Track | From AOS, point when the target has moved a step (1° by default) and inside the antenna's azimuth and elevation limits. Retune when the downlink has moved a step (10 Hz). Tuning continues while the target is outside the pointing limits. |
| Stop | Owner lost, UTC stepping more than 2 s against the monotonic clock, the clock untrusted, the elements going stale, rotator telemetry older than 10 s while tracking, a propagation failure, a local stop, a revoked lease, or LOS. Each sends `Stop` and `Release` once. |
| After | Nothing resumes, whatever the conditions. Tracking again needs a new approval. |

Tests run the tracker through the 2008 ISS pass over FN31 with a simulated station, and stop it once for each cause.

### With the station

`fathomsatellite-station` joins the tracker to the station's [tracking lease](https://github.com/fathomradio/fathom/blob/main/docs/station-api.md#tracking-lease), on a thread of its own that looks at the orbit once a second.

| Matter | Rule |
| --- | --- |
| Asking | Only from the app page, for one pass at a time, at most 15 minutes before the rise. The receive range is the downlink's passband with its Doppler shift and 10 kHz more on each side. |
| Window | From 90 seconds before the rise, so the antenna is there in time, to the set or the end of the lease. |
| Pointing | The station's limits go through the route planner, which gives the rotator's own azimuth and elevation. |
| Tuning | Steps of 20 Hz, or 500 Hz for FM. Each names the dial it was worked out from. A step the radio has not shown after 2 seconds is sent again. |
| The operator's dial | A dial that is neither where a step came from nor where it was going is the operator's. The frequency heard there is worked back to the satellite and held from then on. An FM radio may round a step by up to 5 kHz. |
| Clock | The station's GPS reference when it has one, or else what the operator says. |
| Telemetry | The station says when the rotator is stale, and ends the lease. |
| Contact | Checked by `ContactDraft::review`, then sent as `qso_logged` with a stable id, only while a logger is connected to the station. The page keeps it until then. |

Tests run the real station with a stand-in radio and rotator through the 2008 pass, on a clock that is 30 times as fast. On Linux, building the app and its tests needs the ALSA headers (`libasound2-dev`), for recording from a sound input and for the station.

## Verification strategy

Keep deterministic fixtures for invalid intervals, exact acquisition and loss, overlapping passes, Doppler sign and overflow. Add independently sourced orbital reference vectors, high-latitude observers, date-line crossings, grazing passes, continuous visibility, stale clocks and recorded equipment replies as the corresponding modules land. Report simulated and on-air results separately.
