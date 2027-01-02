"""Write skyfield-passes.txt, the pass times the prediction tests compare with.

Skyfield finds the passes with its own frames, time scales and event search,
over the reference C++ SGP4 in the `sgp4` package. Run it only to change the
cases: `pip install skyfield==1.55 sgp4==2.27`, then run this from here.
"""

from datetime import datetime, timezone
from pathlib import Path

from skyfield.api import EarthSatellite, load, wgs84

HERE = Path(__file__).parent
DAY = 86400.0
ts = load.timescale(builtin=True)


def elements(path, catalog):
    lines = (HERE / path).read_text().splitlines()
    return next(
        (a, b) for a, b in zip(lines, lines[1:])
        if a.startswith(f"1 {catalog}") and b.startswith(f"2 {catalog}")
    )


ISS = ("../../../../examples/iss-2008.tle", "25544")
MOLNIYA = ("sgp4-ver.tle", "08195")
# elements, latitude, longitude, height in metres, mask, start as days after epoch
CASES = [
    (ISS, 41.5, -73.0, 0, 0, 0),
    (ISS, 41.5, -73.0, 0, 10, 0),
    (ISS, -0.2, -78.5, 2850, 0, 0),
    (ISS, 69.65, 18.95, 0, 0, 0),
    (ISS, -33.87, 151.2, 50, 0, 0),
    (ISS, 51.0, 179.9, 0, 0, 0),
    (ISS, 80.0, 0.0, 0, 0, 0),
    (MOLNIYA, 41.5, -73.0, 0, 0, 0),
    (MOLNIYA, -33.87, 151.2, 50, 0, 0),
]

out = [
    "# case TLE_FILE CATALOG LAT LON HEIGHT_M MASK_DEG START_UNIX END_UNIX",
    "# pass AOS_UNIX PEAK_UNIX PEAK_ELEVATION PEAK_RANGE_KM LOS_UNIX AOS_AZIMUTH LOS_AZIMUTH",
]
for (path, catalog), lat, lon, height, mask, days in CASES:
    satellite = EarthSatellite(*elements(path, catalog), None, ts)
    start = satellite.epoch.utc_datetime().timestamp() + days * DAY
    site = wgs84.latlon(lat, lon, height)
    t0, t1 = (ts.from_datetime(datetime.fromtimestamp(
        s, timezone.utc)) for s in (start, start + DAY))
    out.append(f"case {Path(path).name} {catalog} {lat} {lon} {height} {mask} {start:.3f} {start + DAY:.3f}")
    times, kinds = satellite.find_events(site, t0, t1, altitude_degrees=mask)
    aos, peak = None, None
    for t, kind in zip(times, kinds):
        alt, az, distance = (satellite - site).at(t).altaz()
        unix = t.utc_datetime().timestamp()
        if kind == 0:
            aos, peak = (unix, az.degrees), None
        elif kind == 1 and (peak is None or alt.degrees > peak[1]):
            peak = (unix, alt.degrees, distance.km)
        elif kind == 2 and aos and peak:
            out.append(
                f"pass {aos[0]:.2f} {peak[0]:.2f} {peak[1]:.3f} {peak[2]:.2f} "
                f"{unix:.2f} {aos[1]:.2f} {az.degrees:.2f}"
            )
            aos = None
(HERE / "skyfield-passes.txt").write_text("\n".join(out) + "\n")
