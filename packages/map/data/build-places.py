"""Rebuild src/places-data.ts from public domain sources:

Natural Earth 1:110m countries, 1:50m states and provinces and 1:10m time
zones, and the list of zones of the tz database. Usage:
  python3 -I data/build-places.py ne_110m_admin_0_countries.geojson \
    ne_50m_admin_1_states_provinces.geojson ne_10m_time_zones.geojson \
    zone1970.tab NE_COMMIT TZ_COMMIT > src/places-data.ts

Neighbors share each border once, so no gap opens between them. The zones of
Natural Earth are those of 2012. Only North America is taken, where they
still hold.
"""
import json
import re
import sys

countries, states, areas_2012, zones, ne, tz = sys.argv[1:7]
STEP = 100  # hundredths of a degree


def simplify(line, tolerance):
    """Ramer, Douglas and Peucker: leave out what lies near the line."""
    if len(line) < 3:
        return line
    (ax, ay), (bx, by) = line[0], line[-1]
    dx, dy = bx - ax, by - ay
    length = (dx * dx + dy * dy) ** 0.5
    far, at = -1.0, 0
    for n in range(1, len(line) - 1):
        px, py = line[n][0] - ax, line[n][1] - ay
        d = abs(px * dy - py * dx) / length if length else (px * px + py * py) ** 0.5
        if d > far:
            far, at = d, n
    if far <= tolerance:
        return [line[0], line[-1]]
    return simplify(line[: at + 1], tolerance)[:-1] + simplify(line[at:], tolerance)


def build(features, tolerance, keep):
    """Arcs, and for each area its rings as numbers of arcs, ~n when backwards."""
    areas = []
    near = {}
    for props, geometry in features:
        polygons = geometry["coordinates"] if geometry["type"] == "MultiPolygon" else [geometry["coordinates"]]
        rings = []
        for polygon in polygons:
            for ring in polygon:
                points = []
                for lon, lat in ring:
                    p = (round(lon * STEP), round(lat * STEP))
                    if not points or points[-1] != p:
                        points.append(p)
                if points[0] == points[-1]:
                    points.pop()
                if len(points) < 3:
                    continue
                area = abs(sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(points, points[1:] + points[:1]))) / 2
                rings.append((area, points))
        if not rings:
            continue
        biggest = max(area for area, _ in rings)
        rings = [points for area, points in rings if area >= keep or area == biggest]
        for points in rings:
            for n, p in enumerate(points):
                near.setdefault(p, set()).add(frozenset((points[n - 1], points[(n + 1) % len(points)])))
        areas.append((props, rings))
    arcs, known, whole = [], {}, []
    out = []
    for props, rings in areas:
        numbers = []
        for points in rings:
            nodes = [n for n, p in enumerate(points) if len(near[p]) > 1]
            start = nodes[0] if nodes else points.index(min(points))
            turned = points[start:] + points[:start]
            turned.append(turned[0])
            cuts = [n for n, p in enumerate(turned) if n in (0, len(turned) - 1) or len(near[p]) > 1]
            ring = []
            for a, b in zip(cuts, cuts[1:]):
                arc = tuple(turned[a : b + 1])
                if arc in known:
                    ring.append(known[arc])
                elif arc[::-1] in known:
                    ring.append(~known[arc[::-1]])
                else:
                    known[arc] = len(arcs)
                    ring.append(len(arcs))
                    whole.append(list(arc))
                    # A closed arc would shrink to nothing between equal ends.
                    if arc[0] == arc[-1]:
                        half = len(arc) // 2
                        loop = simplify(list(arc[: half + 1]), tolerance)[:-1] + simplify(list(arc[half:]), tolerance)
                        arcs.append(loop if len(loop) > 3 else list(arc))
                    else:
                        arcs.append(simplify(list(arc), tolerance))
            # A small area between few others can shrink to a line. It keeps every point.
            if sum(len(arcs[n if n >= 0 else ~n]) - 1 for n in ring) < 3:
                for n in ring:
                    arcs[n if n >= 0 else ~n] = whole[n if n >= 0 else ~n]
            numbers.append(ring)
        out.append((props, numbers))
    return arcs, out


def packed(arcs):
    lines = []
    for arc in arcs:
        prev, line = (0, 0), []
        for p in arc:
            line += [p[0] - prev[0], p[1] - prev[1]]
            prev = p
        lines.append(",".join(map(str, line)))
    return ";".join(lines)


def show(name, arcs, areas):
    print(f"export const {name}_ARCS =\n  {json.dumps(packed(arcs))}")
    print(f"export const {name}: readonly (readonly [string, string, string])[] = [")
    for (code, title), rings in areas:
        text = ";".join(",".join(map(str, ring)) for ring in rings)
        print(f"  {json.dumps([code, title, text], ensure_ascii=False)},")
    print("]")


def code_of(p):
    code = p["ISO_A2_EH"]
    return code if re.fullmatch("[A-Z]{2}", code) else ""


land = [((code_of(f["properties"]), f["properties"]["NAME_LONG"]), f["geometry"]) for f in json.load(open(countries))["features"]]
inner = [
    ((f["properties"]["iso_3166_2"], f["properties"]["name"]), f["geometry"])
    for f in json.load(open(states))["features"]
    if f["properties"]["iso_a2"] in ("US", "CA", "AU")
]
inner.sort(key=lambda one: one[0])
land.sort(key=lambda one: one[0][1])


def touches(geometry, west, south, east, north):
    polygons = geometry["coordinates"] if geometry["type"] == "MultiPolygon" else [geometry["coordinates"]]
    return any(west < lon < east and south < lat < north for polygon in polygons for lon, lat in polygon[0])


old = [
    ((str(round(f["properties"]["zone"] * 60)), f["properties"]["name"]), f["geometry"])
    for f in json.load(open(areas_2012))["features"]
    if -600 <= f["properties"]["zone"] * 60 <= -210 and touches(f["geometry"], -170, 24, -52, 72)
]


def degrees(text):
    sign = -1 if text[0] == "-" else 1
    digits = text[1:]
    d = 2 if len(digits) in (4, 6) else 3
    value = int(digits[:d]) + int(digits[d : d + 2]) / 60 + (int(digits[d + 2 :]) / 3600 if len(digits) > d + 2 else 0)
    return round(sign * value, 2)


rows = []
for line in open(zones, encoding="utf-8"):
    if line.startswith("#"):
        continue
    codes, where, name = line.rstrip("\n").split("\t")[:3]
    lat, lon = re.fullmatch(r"([+-]\d+)([+-]\d+)", where).groups()
    rows.append(f"{name} {degrees(lat)} {degrees(lon)} {codes}")

print("// Generated by data/build-places.py. Do not edit. All of it is public domain.")
print("// Natural Earth 1:110m countries and 1:50m states, naturalearthdata.com,")
print(f"// nvkelso/natural-earth-vector@{ne[:12]}. Zones in use: tz database, eggert/tz@{tz[:12]}.")
print("// Arcs are delta-encoded lon,lat pairs in hundredths of a degree.")
show("COUNTRIES", *build(land, 0, 0))
show("STATES", *build(inner, 6, 400))
print("/** Standard time in 2012, in minutes from UTC, in North America. */")
show("OFFSETS", *build(old, 6, 400))
SHORT = {"Africa": "AF", "Antarctica": "AN", "Asia": "AS", "Europe": "EU", "North America": "NA", "Oceania": "OC", "South America": "SA"}
parts = {}
for f in json.load(open(countries))["features"]:
    p = f["properties"]
    if p["CONTINENT"] in SHORT:
        parts.setdefault(SHORT[p["CONTINENT"]], []).append(code_of(p) or p["NAME_LONG"])
print("/** The countries of each continent by their code, or by their name when they have none. */")
print("export const CONTINENTS: Readonly<Record<string, readonly string[]>> = {")
for name in sorted(parts):
    print(f"  {name}: {json.dumps(sorted(parts[name]), ensure_ascii=False)},")
print("}")
print("/** Zone, latitude, longitude and countries of its principal place. */")
print("export const ZONES =\n  " + json.dumps(";".join(rows)))
