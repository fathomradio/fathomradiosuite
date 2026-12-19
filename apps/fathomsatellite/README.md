<h1><img src="brand/wordmark.svg" alt="FathomSatellite" height="56"></h1>

Check the visibility interval and received frequency of a supplied satellite pass. This offline CLI uses times and a radial speed that you provide. Orbit propagation, live tracking and radio control are planned.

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

## Verify

Install rustfmt, Clippy and cargo-deny. Run these checks from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo deny check
```

Both crates are private to the workspace. [MIT license](LICENSE).
