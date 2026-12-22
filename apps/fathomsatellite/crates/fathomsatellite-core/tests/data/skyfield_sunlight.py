"""Write skyfield-sunlight.txt, the sunlight the prediction tests compare with.

Skyfield takes the sun from the JPL DE421 ephemeris and finds when the line
from the satellite to the middle of the sun clears the Earth. Run it only to
change the cases: `pip install skyfield==1.55 sgp4==2.27 skyfield-data==7.0.0`,
then run this from here.
"""

from datetime import datetime, timezone
from pathlib import Path

from skyfield.api import EarthSatellite, Loader, wgs84
from skyfield.searchlib import find_discrete
from skyfield_data import get_skyfield_data_path

HERE = Path(__file__).parent
DAY = 86400.0
load = Loader(get_skyfield_data_path())
ts = load.timescale(builtin=True)
planets = load("de421.bsp")
earth, sun = planets["earth"], planets["sun"]


def at(unix):
    return ts.from_datetime(datetime.fromtimestamp(unix, timezone.utc))


def elements(path, catalog):
    lines = (HERE / path).read_text().splitlines()
    return next(
        (a, b) for a, b in zip(lines, lines[1:])
        if a.startswith(f"1 {catalog}") and b.startswith(f"2 {catalog}")
    )


out = [
    "# sun UNIX LAT LON ELEVATION AZIMUTH, without refraction",
    "# case TLE_FILE CATALOG START_UNIX END_UNIX LIT_AT_START",
    "# cross UNIX LIT_AFTER",
]
# A spread of seasons and hours, from 2000 to 2049.
for n in range(40):
    unix = 946_684_800 + n * 39_446_231
    for lat, lon in [(41.5, -73.0), (-33.87, 151.2), (69.65, 18.95)]:
        alt, az, _ = (earth + wgs84.latlon(lat, lon)).at(at(unix)).observe(sun).apparent().altaz()
        out.append(f"sun {unix} {lat} {lon} {alt.degrees:.4f} {az.degrees:.4f}")

for path, catalog, days in [
    ("../../../../examples/iss-2008.tle", "25544", 2),
    ("sgp4-ver.tle", "08195", 3),
]:
    satellite = EarthSatellite(*elements(path, catalog), None, ts)
    start = satellite.epoch.utc_datetime().timestamp()

    def lit(t):
        return satellite.at(t).is_sunlit(planets)

    lit.step_days = 60 / DAY
    end = start + days * DAY
    out.append(f"case {Path(path).name} {catalog} {start:.3f} {end:.3f} {int(lit(at(start)))}")
    times, after = find_discrete(at(start), at(end), lit)
    out += [f"cross {t.utc_datetime().timestamp():.2f} {int(a)}" for t, a in zip(times, after)]
(HERE / "skyfield-sunlight.txt").write_text("\n".join(out) + "\n")
