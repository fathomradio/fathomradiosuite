<h1><img src="brand/wordmark.svg" alt="FathomSatellite" height="56"></h1>

Predict satellite passes and check the received frequency of a pass. Orbital elements and transmitter data come from files of yours, or are downloaded when you ask. Everything else runs offline. With `fathom-stationd` running, the app page can track a pass with the receiver and antenna that you lend it. It never transmits.

Part of the [Fathom suite](https://github.com/fathomradio/fathom). See the [architecture](docs/architecture.md), [roadmap](docs/roadmap.md) and [contribution workflow](CONTRIBUTING.md).

## Try it

Use stable Rust with Cargo. No network, radio or account is needed for the example.

```sh
cargo run --locked -q -p fathomsatellite-cli -- preview 1700000000 1700000600 1700000300 145800000 -5000
```

```text
Offline preview | Visible | downlink 145802432 Hz
```

Times are acquisition, loss and observation in Unix seconds. The supplied 145.8 MHz carrier shifts upward because the satellite is approaching at 5,000 m/s. The example uses synthetic inputs. Run `fathomsatellite --help` for the argument order. Invalid requests exit with code 2 and write diagnostics to stderr.

### Predict passes

```sh
cargo run --locked -q -p fathomsatellite-cli -- passes examples/iss-2008.tle 41.5 -73 0 1222000000 12 10 --clock-uncertainty 0.5
```

```text
ISS (ZARYA) 25544 | 1 passes
  AOS 2008-09-21T23:17:33Z az 216 | max 2008-09-21T23:20:24Z el 49.0 az 140 | LOS 2008-09-21T23:23:16Z az 064
```

The arguments are the elements file, the observer's latitude, longitude and height in meters, the start in Unix seconds, the number of hours to search and an optional horizon mask in degrees. The example observer is the center of grid FN31. The elements are a 2008 ISS set published with the SGP4 documentation, so they say nothing about the satellite today. The file can contain TLE text, OMM JSON or OMM CSV. Records that fail checksums or validation are reported on stderr and skipped. The output warns about aging, stale or future-dated elements. Without `--clock-uncertainty`, it also warns that the clock accuracy is unknown, because acquisition times are no better than the clock. This command downloads nothing. You choose when elements are refreshed.

Add `--publish` to send each pass to `fathom-stationd` (default `127.0.0.1:7311`, loopback only) for FathomMap. Each pass becomes a station API 1.5 `map_observation` on the `satellite` layer, marked as a prediction. It is placed at the point below the satellite at maximum elevation, at that time, with the ground track from acquisition to loss and the footprint where the satellite is above the horizon at that moment. A 1.4 station shows only the point. The pass is keyed by catalog number and acquisition second, so publishing the same search again replaces it. With no station running, the output ends with `not published:` and the reason. Publishing never tunes, points or keys anything. Building the CLI needs read access to the [Fathom foundation](https://github.com/fathomradio/fathom) for `fathom-ipc`.

### Draw a ground track

```sh
cargo run --locked -q -p fathomsatellite-cli -- track examples/iss-2008.tle 1222000000 60 600 10
```

```text
ISS (ZARYA) 25544 | 7 points | 2 pieces
  2008-09-21T12:26:40Z lat 2.20 lon 56.65 alt 356 km | footprint 1240 km
  2008-09-21T12:36:40Z lat 31.89 lon 81.69 alt 355 km | footprint 1236 km
  2008-09-21T12:46:40Z lat 51.02 lon 126.35 alt 356 km | footprint 1239 km
  crosses 180° at lat 42.62
  2008-09-21T12:56:40Z lat 42.42 lon -178.68 alt 352 km | footprint 1230 km
  2008-09-21T13:06:40Z lat 15.35 lon -147.72 alt 349 km | footprint 1221 km
  2008-09-21T13:16:40Z lat -15.46 lon -125.22 alt 355 km | footprint 1236 km
  2008-09-21T13:26:40Z lat -42.43 lon -94.34 alt 368 km | footprint 1268 km
```

The arguments are the elements file, the start in Unix seconds, the minutes to cover, the step in seconds and an optional mask in degrees. Each line is the point below the satellite, its height above the WGS84 ellipsoid, and the ground radius of the area that sees it above the mask. The track is split where it crosses the antimeridian, so a map does not draw a line across the world. No observer is needed.

### Preview Doppler through a transponder

```sh
cargo run --locked -q -p fathomsatellite-cli -- doppler examples/iss-2008.tle 41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000 60
```

```text
ISS (ZARYA) 25544 | 2008-09-21T23:15:31Z to 2008-09-21T23:25:18Z | inverting transponder | satellite fixed
  at the satellite: down 435850000 Hz, up 145950000 Hz
  2008-09-21T23:15:31Z el 0.0 rate -6.95 km/s | down 435860106 Hz (+10106) | up 145946616 Hz (-3384)
  2008-09-21T23:16:31Z el 4.2 rate -6.89 km/s | down 435860024 Hz (+10024) | up 145946643 Hz (-3357)
  2008-09-21T23:17:31Z el 9.8 rate -6.73 km/s | down 435859786 Hz (+9786) | up 145946723 Hz (-3277)
  2008-09-21T23:18:31Z el 18.4 rate -6.26 km/s | down 435859104 Hz (+9104) | up 145946952 Hz (-3048)
  2008-09-21T23:19:31Z el 34.1 rate -4.60 km/s | down 435856689 Hz (+6689) | up 145947760 Hz (-2240)
  2008-09-21T23:20:31Z el 48.6 rate +0.77 km/s | down 435848885 Hz (-1115) | up 145950373 Hz (+373)
  2008-09-21T23:21:31Z el 29.7 rate +5.20 km/s | down 435842437 Hz (-7563) | up 145952533 Hz (+2533)
  2008-09-21T23:22:31Z el 16.1 rate +6.42 km/s | down 435840665 Hz (-9335) | up 145953126 Hz (+3126)
  2008-09-21T23:23:31Z el 8.4 rate +6.79 km/s | down 435840135 Hz (-9865) | up 145953303 Hz (+3303)
  2008-09-21T23:24:31Z el 3.2 rate +6.92 km/s | down 435839946 Hz (-10054) | up 145953367 Hz (+3367)
  2008-09-21T23:25:18Z el 0.0 rate +6.95 km/s | down 435839890 Hz (-10110) | up 145953385 Hz (+3385)
Preview only: nothing tunes or keys a radio.
```

The arguments are the elements file, the observer's latitude, longitude and height, the start in Unix seconds, the hours to search, the transponder's uplink passband (low to high), its downlink passband, the downlink frequency to listen on at the satellite, and an optional step in seconds. The uplink's low end comes down on the first downlink frequency, so a downlink written high to low is an inverting transponder. This one is made up, and the ISS has no linear transponder. The output covers the first pass above the horizon. It holds one frequency fixed at the satellite, the usual way to work a linear transponder. Each line gives the downlink heard on the ground and the uplink that would arrive on the matching frequency, with their shifts. The model is first order; calibration is the optional dial offsets below. It is a preview: nothing is tuned or keyed, and these figures must never be sent to a radio as an uplink without the station owner's authorization.

Some operators hold one ground frequency still and correct only the other. `--strategy downlink` keeps the receiver on the listening frequency and moves only the uplink; `--strategy uplink` keeps the transmitter on the matching uplink and moves only the receiver. Either way the spot at the satellite drifts, and each line shows where it is. `--down-offset` and `--up-offset` are your radio's measured dial error, dial minus true, in Hz. They shift the printed frequencies to what the dials would read; the shifts in brackets stay true Doppler.

```sh
cargo run --locked -q -p fathomsatellite-cli -- doppler examples/iss-2008.tle 41.5 -73 0 1222038000 1 145900000-146000000 435900000-435800000 435850000 120 --strategy downlink --down-offset 600 --up-offset -250
```

```text
ISS (ZARYA) 25544 | 2008-09-21T23:15:31Z to 2008-09-21T23:25:18Z | inverting transponder | downlink held
  held on the ground: down 435850000 Hz
  dial offsets: down +600 Hz, up -250 Hz (frequencies below are dial readings; shifts are true Doppler)
  2008-09-21T23:15:31Z el 0.0 rate -6.95 km/s | down 435850600 Hz (+0) | up 145956472 Hz (+6722) | at satellite down 435839894 Hz
  2008-09-21T23:17:31Z el 9.8 rate -6.73 km/s | down 435850600 Hz (+0) | up 145956259 Hz (+6509) | at satellite down 435840214 Hz
  2008-09-21T23:19:31Z el 34.1 rate -4.60 km/s | down 435850600 Hz (+0) | up 145954199 Hz (+4449) | at satellite down 435843311 Hz
  2008-09-21T23:21:31Z el 29.7 rate +5.20 km/s | down 435850600 Hz (+0) | up 145944719 Hz (-5031) | at satellite down 435857563 Hz
  2008-09-21T23:23:31Z el 8.4 rate +6.79 km/s | down 435850600 Hz (+0) | up 145943188 Hz (-6562) | at satellite down 435859865 Hz
  2008-09-21T23:25:18Z el 0.0 rate +6.95 km/s | down 435850600 Hz (+0) | up 145943025 Hz (-6725) | at satellite down 435860110 Hz
Preview only: nothing tunes or keys a radio.
```

A held frequency can drive the link out of a narrow passband. The command then stops with the time it happens rather than printing figures outside the transponder.

### See what is up next

```sh
cargo run --locked -q -p fathomsatellite-cli -- next examples/iss-2008.tle 41.5 -73 0 1222038000 12 --min-peak 20 --utc-offset -04:00
```

```text
3 passes in 12 h from 2008-09-21T19:00:00-04:00
warning: clock accuracy unknown
ISS (ZARYA) 25544: in 15 min, rises 2008-09-21T19:15:31-04:00 222 SW, peaks 49 degrees at 2008-09-21T19:20:24-04:00 140 SE, sets 2008-09-21T19:25:18-04:00 059 NE, up 9 min
ISS (ZARYA) 25544: in 1 h 51 min, rises 2008-09-21T20:51:12-04:00 266 W, peaks 22 degrees at 2008-09-21T20:55:53-04:00 338 N, sets 2008-09-21T21:00:35-04:00 049 NE, up 9 min
ISS (ZARYA) 25544: in 6 h 39 min, rises 2008-09-22T01:39:01-04:00 305 NW, peaks 89 degrees at 2008-09-22T01:43:57-04:00 034 NE, sets 2008-09-22T01:48:51-04:00 126 SE, up 9 min
```

`next` merges the passes of every satellite in the file in the order they start, one line each, so it also reads well aloud. Times left count from the start time you give. `--only 25544,43017` keeps your favorites by catalog number, `--min-peak` drops low passes, and `--limit` shortens the list. Times are UTC unless you give your clock's offset with `--utc-offset`. The offset is fixed for the whole list, so change it yourself when daylight saving starts or ends.

### Be told when a pass is coming

```sh
cargo run --locked -q -p fathomsatellite-cli -- watch examples/iss-2008.tle 41.5 -73 0 --min-peak 20 --utc-offset -04:00 --test 1222038000 3
```

```text
ISS (ZARYA) 25544 rises in 5 min, 2008-09-21T19:15:31-04:00 222 SW, peaks 49 degrees at 2008-09-21T19:20:24-04:00 140 SE, sets 2008-09-21T19:25:18-04:00
ISS (ZARYA) 25544 has set 2008-09-21T19:25:18-04:00 059 NE
ISS (ZARYA) 25544 rises in 5 min, 2008-09-21T20:51:12-04:00 266 W, peaks 22 degrees at 2008-09-21T20:55:53-04:00 338 N, sets 2008-09-21T21:00:35-04:00
ISS (ZARYA) 25544 has set 2008-09-21T21:00:35-04:00 049 NE
```

`--test` runs through a stretch of time at once. Leave it out and `watch` keeps running by your computer's clock until you stop it with Ctrl+C. `--lead` sets how many minutes ahead it speaks up. `--run notify-send` also shows each line as a desktop notification on Linux; any program that takes the line as its one argument works. `--publish` also tells `fathom-stationd` every 15 seconds which satellites are above your horizon, so FathomMap can show them and FathomLogger can offer the name for a contact. Each pass is announced once. Put newer elements in the file and `watch` uses them without a restart. `watch` never downloads elements, and it never tunes or points anything.

### Plan a rotator route

```sh
cargo run --locked -q -p fathomsatellite-cli -- route examples/iss-2008.tle 41.5 -73 0 1222038000 1 -180 180 0 90 --az-rate 6
```

```text
ISS (ZARYA) 25544 | 2008-09-21T23:15:31Z to 2008-09-21T23:25:18Z | route normal | pointing lost about 50 s
  2008-09-21T23:15:31Z sky az 221.8 el 0.0 | rotator az -138.2 el 0.0
  2008-09-21T23:16:31Z sky az 219.9 el 4.2 | rotator az -140.1 el 4.2
  2008-09-21T23:17:31Z sky az 216.6 el 9.8 | rotator az -143.4 el 9.8
  2008-09-21T23:18:31Z sky az 210.1 el 18.4 | rotator az -149.9 el 18.4
  2008-09-21T23:19:31Z sky az 192.5 el 34.1 | rotator az -167.5 el 34.1
  2008-09-21T23:20:31Z sky az 130.7 el 48.6 | rotator az 130.7 el 48.6
  2008-09-21T23:21:31Z sky az 81.8 el 29.7 | rotator az 81.8 el 29.7
  2008-09-21T23:22:31Z sky az 68.3 el 16.1 | rotator az 68.3 el 16.1
  2008-09-21T23:23:31Z sky az 62.9 el 8.4 | rotator az 62.9 el 8.4
  2008-09-21T23:24:31Z sky az 60.1 el 3.2 | rotator az 60.1 el 3.2
  2008-09-21T23:25:18Z sky az 58.7 el 0.0 | rotator az 58.7 el 0.0
  issue 2008-09-21T23:20:31Z: unwind from -168° to 131°, pointing lost 50 s
Plan only: nothing is sent to a rotator.
```

After the observer and search window come the rotator's mechanical azimuth range, then its elevation range. `-180 180` is a rotator whose stop is at south; use `0 360` for a stop at north and `0 450` for one with a quarter-turn overlap. This pass crosses south, so the rotator must swing back nearly a full turn, about 50 s at 6°/s, while the satellite moves on. An elevation range up to 180° lets it point the other way up and follow the whole pass:

```sh
cargo run --locked -q -p fathomsatellite-cli -- route examples/iss-2008.tle 41.5 -73 0 1222038000 1 -180 180 0 180 --az-rate 6
```

```text
ISS (ZARYA) 25544 | 2008-09-21T23:15:31Z to 2008-09-21T23:25:18Z | route flip | pointing held throughout
  2008-09-21T23:15:31Z sky az 221.8 el 0.0 | rotator az 41.8 el 180.0
  2008-09-21T23:16:31Z sky az 219.9 el 4.2 | rotator az 39.9 el 175.8
  2008-09-21T23:17:31Z sky az 216.6 el 9.8 | rotator az 36.6 el 170.2
  2008-09-21T23:18:31Z sky az 210.1 el 18.4 | rotator az 30.1 el 161.6
  2008-09-21T23:19:31Z sky az 192.5 el 34.1 | rotator az 12.5 el 145.9
  2008-09-21T23:20:31Z sky az 130.7 el 48.6 | rotator az -49.3 el 131.4
  2008-09-21T23:21:31Z sky az 81.8 el 29.7 | rotator az -98.2 el 150.3
  2008-09-21T23:22:31Z sky az 68.3 el 16.1 | rotator az -111.7 el 163.9
  2008-09-21T23:23:31Z sky az 62.9 el 8.4 | rotator az -117.1 el 171.6
  2008-09-21T23:24:31Z sky az 60.1 el 3.2 | rotator az -119.9 el 176.8
  2008-09-21T23:25:18Z sky az 58.7 el 0.0 | rotator az -121.3 el 180.0
Plan only: nothing is sent to a rotator.
```

The planner tries the plain route, the flipped one and one that goes over the top through a high pass, fits each to the azimuth range with the fewest unwinds, and keeps the one that loses pointing for the least time. It reports unwinds, azimuths the rotator cannot reach, elevation outside its range and, with `--az-rate` or `--el-rate`, moves faster than the rotator turns. `--step` sets the spacing in seconds (60 by default); an unwind is placed at the first step past the stop. This is a plan only: the station owner checks cable wrap, end stops and slew limits and decides whether anything moves.

### Download elements and transmitter data

```sh
cargo run --locked -q -p fathomsatellite-cli -- fetch
```

This is one of the two commands that use the network; the other is `app` below. It asks once for each list that is on, and prints how many records each holds, when it was found up to date, and the file it is kept in. Give that file to `passes`, `next` or `watch`.

| Name | What it is | At first |
| --- | --- | --- |
| `celestrak` | Amateur satellites from CelesTrak | on |
| `amsat` | Amateur satellites from AMSAT | off |
| `satnogs-elements` | A long list from SatNOGS DB, used only for satellites that the others lack | on |
| `satnogs-transmitters` | Active transmitters from SatNOGS DB | on |

Name one to ask for only that, such as `fetch amsat`. `--data` keeps the files in another folder. SatNOGS DB is the work of volunteers and is shared under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).

These sites serve everyone for free, so the rules are strict. No list is asked for again within 2 hours of an answer. When a site refuses, fails or says that a file moved, nothing asks it again until you do. A file that cannot be used never replaces the last good one. A request holds the address of the file and no more: not your location, your call or what you do with the data.

## Track a pass

Start `fathom-stationd` with your radio, `--panel` and, for an antenna, `--rotctld`. Then start `fathomsatellite app`, choose a pass and open **Track this pass**. You can start from 15 minutes before the rise. Choose what to use, enter how accurate this computer's clock is, and press **Start tracking**. Nothing moves until you press **Allow** on the Station page.

- The receiver follows the Doppler shift of the downlink. Turn the dial whenever you like, and it goes on from there.
- **Also set the transmit frequency (split)** sets what the radio transmits on, by split, with the mode and a CTCSS tone, as well. You key the radio yourself. See [Work both ways](#work-both-ways).
- The antenna goes to the point of rise 90 seconds early and then follows. The route takes the rotator's limits and cable wrap into account.
- It ends when the satellite sets, when you press **Stop** on either page, or when the station, radio, rotator or clock is lost. It never starts again by itself.
- The station lends for at most 30 minutes, so a longer pass is tracked for that long.

A station with a GPS clock tells how exact the time is, and that is used instead of what you typed. The clock must be right to within a second.

### Use a frequency converter

For a band that the radio does not have, enter the converter or transverter between the antenna and the radio under **Settings > Station > Frequency converters**. `2400-2450: 2256` says that 2400 to 2450 MHz comes out 2256 MHz lower, so 2401 MHz is received with the radio on 145 MHz. Receiving and transmitting have a field each.

- It is used for every downlink and uplink that lies in its range, and for no other. The page shows the radio's frequency before you start tracking.
- Enter the converter's frequency as measured, such as `2400-2450: 2256.0123`, and the error of its oscillator is corrected.
- Downlink, uplink, filters and logged contacts are always what is on the air. Only the radio, and other apps that read it from the station, show the lower frequency.
- A converter that turns the band around, with its oscillator above the signal, is not supported.
- A transverter often takes much less power than the radio gives. Set the power yourself: the app does not.

### Work both ways

The station needs `--arm-tx` and a radio connected through rigctld for this. It sends on `VFOB`, or on the VFO named with `--uplink-vfo`.

- In a linear transponder the uplink goes along with the spot you listen to. An inverting one swaps the sidebands, and the page chooses the transmit mode to match.
- If your own signal comes down beside the spot, turn the transmit dial until it fits. That difference is kept for the rest of the pass. **Recenter** takes it away and goes back to the downlink you chose.
- Nothing is changed while the radio transmits. The next change comes when you let go of the key.
- **Set it once, and again when I press Recenter** sets the uplink one time instead of all the time, for a radio that has to change its VFO to be set. **Recenter** sets it again.
- When it ends, the radio gets back the split, transmit frequency, mode and tone it had.

An uplink is offered only for a confirmed transmitter of the amateur service. The published data can be wrong or old: check the satellite's schedule and what your license allows.

### Record a pass

**Record the pass** writes a WAV file from the rise until tracking ends. The sound comes from the input that carries your receiver, or from FathomSDR's receive stream (`--stream` names another address than `127.0.0.1:7312`). It never opens an output, and a recording that fails does not stop the pass.

- While the station transmits, the file gets silence. A key that you press at the radio itself counts too when the station is started with `--arm-tx` and reaches the radio through `rigctld`. It asks the radio every half second, so the file gets silence from up to 1.5 seconds before. A station that only receives never asks, and then a receiver that plays your own voice is recorded.
- Sound that never arrived is silence too, so the times in the file stay right.
- A small JSON file beside it says which satellite it was, when it began, the frequency, the mode, what reads the signal, and how much is silent. It holds no location or callsign.
- After a pass in FM the app says when the recording holds nothing but the receiver's steady noise, and the JSON file says so too. It can put such a recording into `noise-only` beside the others if you choose that. Nothing is deleted. A weak signal, a squelch or a change of volume counts as something, so a doubtful recording stays where it is. Tried with 26 recorded passes, it kept all 15 in which a satellite was heard. It has not been tried with a live pass, so listen before you delete one.
- The files go to `recordings` in the app's data folder. `--recordings` names another one. They stay there until you delete them: a full pass of 15 minutes at 48,000 samples a second takes 86 MB.

The recording is also put on the list that all Fathom apps on this computer share, unless it holds nothing but noise. **Recordings** at the top shows that list. FathomCW and FathomDigital can open the recording from theirs to decode it.

A connected FathomLogger with its history turned on notes when a recording began and ended.

### Read a pass as it comes in

While a tracked satellite is up, the app tells the station which mode reads the chosen downlink, when FathomDigital has that mode. FathomDigital changes to it and starts listening, and goes back when tracking ends. It does so only after you turn on **Switch to the satellite's mode while FathomSatellite tracks a pass** there, under **Frequency**, and it leaves a mode that you choose meanwhile. Choose the sound input that carries your receiver in FathomDigital first.

A mode is named only when the published description leaves no doubt: a BPSK or FSK signal must say packet and not telemetry, at a speed that FathomDigital reads. The telemetry of FUNcube satellites is read too, in USB with the dial 1500 Hz below the published frequency. So are the packets of AMSAT-EA's HADES-SA, HADES-L and UNNE-1B, in FM. Nothing here makes anything transmit. It needs a station with API 1.22.

**Log a contact** takes a call, a grid and the satellite with both frequencies, and hands them to FathomLogger once you have checked them. FathomLogger must be connected to the station. If it is not, the page says so and keeps the contact for another try. `--station` names another address on this computer than `127.0.0.1:7311`.

**With several radios** at the station, **Track this pass** also lists them. The one you choose is used for passes and contacts from then on, and is kept in `radio.json` in the app's data folder. When it is not running nothing is tracked: another radio is never used instead. It cannot be changed while a pass is tracked, nor when the app was started with `--station`.

This has been tried with a simulated radio and rotator, not yet with real ones.

## App view

The app view shows the same predictions in a window: the next passes in order, the selected pass on [FathomMap](https://github.com/fathomradio/fathom/tree/main/packages/map) with its ground track, a sky chart, and where the satellite is now. It needs Node 24, `wasm-bindgen` 0.2.130 (`cargo install wasm-bindgen-cli --version 0.2.130`) and read access to the Fathom foundation.

```sh
npm run foundation   # checks out the pinned map, theme and UI packages
npm ci
npm run wasm         # builds the predictions for the browser
npm run build
cargo run --locked -q -p fathomsatellite-cli -- app      # http://127.0.0.1:43121, this computer only
```

Enter your grid, or take over the callsign, grid and height kept on the station panel with one button. Then press **Download orbital data…**, or **Open orbital data…** for a file of TLE text, OMM JSON or OMM CSV. The page keeps your grid and your own files in the browser on this device. The page is not allowed to connect anywhere but to `fathomsatellite app`, which does the downloading. `npm run preview` shows the page without it, and then there are no downloads. **Explore sample passes** uses the 2008 elements and does not touch what you saved. Under **Filters** you choose how far ahead to search and the lowest peak elevation, and can show only your favorites. Your callsign, grid square, height and horizon mask are in **Settings**, under **Station**. The list, times and directions work by keyboard and screen reader without the map.

**Help** has a short guide for getting started, this manual with a search, the keyboard shortcuts, an explanation of radio terms, and what the page uses the internet for. The manual opens again where you stopped reading, and all of it works without a network. Press `?` for the shortcuts and `S` for **Settings**.

With the local app, **Open data folder** under **About and support** shows the folder with its downloads and settings in the file manager.

The support report, below it, says how the planner is set and what went wrong. Your call, grid, partners, own sources, addresses and files are left out. Read it, add what happened, and save or copy it: nothing is sent.

**Settings**, under **Orbital data**, asks for the lists above when you press **Refresh all now**, or once a day after you turn that on. It is off at first. Each list shows how many records it holds, how old they are, how many are used, and what went wrong. Everything downloaded is kept, so the page works without a network. **Add a download address** adds a list of your own from an `https` address, with a name and password or a token if it needs one. The login is kept in a file that only your account can read, is sent only to that address, and is never shown again. Start `app` with `--watch my.tle` to use a file on this computer and read it again whenever it changes.

**Work offline**, beside it, keeps the app off the internet: no list is asked for, not even once a day, and no announcement goes to a phone. `fathomsatellite fetch` refuses too while it is on. It is kept for the next start, and your other choices come back when you turn it off. Predictions, kept lists, watched files, the station and the other apps on this computer go on.

**Check for updates once a day**, under **Updates** there, is off at first. With it on, the app asks github.com for the list of versions and shows a newer one. A button opens its page in the browser. Nothing is downloaded or installed, and older versions are listed for going back. **Work offline** holds it back too.

**Transmitters** beside the selected pass lists the published downlinks and uplinks of the satellite. Under each frequency is the one to tune to or transmit on right now, corrected for Doppler. **Select** fills in the downlink, at the middle of a passband, and the page keeps it for that satellite. Until you choose, it uses a confirmed transmitter that your radio covers. The uplinks are for reading only. **Filters** can keep only satellites with an FM, linear, digital or SSTV transmitter, with an uplink, or with frequencies that your radio covers.

**Workable soon** lists the satellites that rise within the hour or stay up for five minutes more. It parts those you can work from those you can only hear, using the ranges you typed under **Filters**, and says when it is missing a range or a published frequency. Check one, or all of a group, to keep it on the map with its coverage.

**Plan ahead** sets another date and time to see passes for, which stands still or runs at 1, 10 or 60 times normal speed. The clock says so. At another time nothing is announced, tracked or logged. **Back to now** returns to this device's clock.

**Check antenna pointing**, in **Settings** under **Station**, shows the true directions of the sun and the moon. Point the antenna at one of them, type what the rotator reads, and it says how far off that is. It turns nothing. The directions are good to about 0.3° and leave out the bending of the air, which matters below 10°.

**Announcements**, in **Settings**, says when a pass is coming, when it rises, before and as a partner has it too, and when it has set, for as long as the page is open. Choose how many minutes ahead, and whether it is shown, also spoken, or off. You can change the wording: `{name} rises in {lead} in the {direction}` fills in the satellite, the lead and the direction. **Test** announces the selected pass. Spoken announcements have a voice, speed, pitch and volume of their own, and read partners' calls letter by letter or as Alfa, Bravo, Charlie. They play on the device's default audio output, so make sure that it is not the radio's. Only voices on this device are used, never ones that send the words to a service. The first wording gets an English voice, and your own words get the device's default one. Under **Send to a phone** you can add one `https` address of a push service that takes plain text. Then `fathomsatellite app` sends it the words of each announcement as it happens, and nothing else. What cannot be sent within a minute is dropped, not sent late. The address and its login are kept like those of a download.

The timeline above the map shows the next 24 hours. A taller bar means a higher peak, and passes that overlap are on separate rows. The selected pass has a countdown, its elevation over time, the age of its elements, and the satellite's range, speed and heading. Enter a downlink in MHz to see where you would hear it now. It is kept for each satellite. The arrows beside the name step through every satellite, also one that has no pass in the list. Its next pass within ten days is shown, or that there is none.

The map shows where the selected satellite was, where it goes, and the time at every ten minutes. The part of the pass that a partner shares is wide and named. Point at a satellite to see its coverage, its direction and its corrected frequencies. The panel beside the map shows the same for the selected one, so it also works by keyboard.

**Opened or pasted orbital data**, in **Settings** under **Orbital data**, lists what you opened. Open more files or paste orbital data, and switch each source on or off. Opening a file with the same name replaces the old one. When two sources have the same satellite, the newest elements are used, unless you mark a source to be used even when others are newer. **Edit orbital data** beside the selected pass puts the elements of that satellite into the box, and what you save is used first.

**Sked partners** plans passes with other stations. Add one on each line, such as `K1ABC FN31pr 120 ft 5° evenings`: call and grid, then height, lowest elevation and notes if you like. A line with a call you already have updates it. Passes that you share for long enough are marked in the list and on the timeline, and the selected pass shows from when to when. A partner too far away for a satellite's orbit is marked as such. You can have shared passes selected first, or show only those. **Copy my details** gives you a line to send. Partners stay in the browser on this device.

The list marks the passes that may be visible to the eye: the satellite is in sunlight while your sky is dark. Under **Filters** you choose how far below the horizon the sun must be, and can show **Visible passes only**. Many satellites are too faint to see, and the page knows nothing of the weather.

**Display**, in **Settings**, has 30 themes and shows distances, heights and speeds in kilometers or miles. It switches the timeline, the map and each chart on or off, sets the color, style, width and opacity of each line on the map and how many minutes of track to draw, and arranges the readings of the satellite: which ones, in what order, and which stand out. A horizon chart shows the pass as you see it looking that way. The Earth's shadow can be drawn on the map for the selected satellite's height, and a satellite inside it says so.

**Export to calendar** saves the coming passes in the list as an `.ics` file. Set how early to be reminded and how high a pass must peak to remind you. The file does not hold your location. Predictions drift as elements age, so save a new file after you open newer elements. Its times move a little, so remove the older events first.

It shows predictions only and never tunes or points anything. There is no installer yet.

## Verify

Install rustfmt, Clippy and cargo-deny. Run these checks from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo deny check
```

For the app view, run `npm run typecheck`, `npm run lint`, `npm test` and `npm run build` after the steps in [App view](#app-view).

The crates are private to the workspace. The source is under the GNU General Public License, version 2 or later: [LICENSE](LICENSE). Built programs contain Apache-2.0 libraries and are distributed under version 3 or later. [NOTICE.md](NOTICE.md) has the copyright notice and the parts under other licenses.
