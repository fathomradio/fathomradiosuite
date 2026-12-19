<h1><img src="brand/wordmark.svg" alt="FathomSatellite" height="56"></h1>

Predict satellite passes from orbital elements you supply, and check the received frequency of a pass. Everything runs offline. Live tracking and radio control are planned.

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

The arguments are the elements file, the observer's latitude, longitude and height in metres, the start in Unix seconds, the number of hours to search and an optional horizon mask in degrees. The example observer is the centre of grid FN31. The elements are a 2008 ISS set published with the SGP4 documentation, so they say nothing about the satellite today. The file can contain TLE text or, with a `.json` name, OMM JSON. Records that fail checksums or validation are reported on stderr and skipped. The output warns about aging, stale or future-dated elements. Without `--clock-uncertainty`, it also warns that the clock accuracy is unknown, because acquisition times are no better than the clock. Nothing is downloaded. You choose when elements are refreshed.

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

## Verify

Install rustfmt, Clippy and cargo-deny. Run these checks from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo deny check
```

Both crates are private to the workspace. [MIT license](LICENSE).
