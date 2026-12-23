import assert from "node:assert/strict"
import { test } from "node:test"

import { normalizeLon, parseLocator, path, solarElevation, type LatLon } from "./geo.ts"
import {
  MERCATOR_MAX_LAT,
  darkness,
  darkPath,
  darkStrips,
  graticule,
  maidenheadLines,
  nightShade,
  project,
  projectionChoiceId,
  projectionChoices,
  projectLine,
  rangeRings,
  toPathData,
  unproject,
  type Projection,
} from "./projection.ts"

const home = parseLocator("FN31")!.center
const mercator: Projection = { kind: "mercator" }
const azimuthal: Projection = { kind: "azimuthal", home }

function close(a: number, b: number, eps = 1e-6) {
  assert.ok(Math.abs(a - b) < eps, `${a} vs ${b}`)
}

test("mercator corners and round trip", () => {
  const ne = project(mercator, { lat: MERCATOR_MAX_LAT, lon: 180 })!
  close(ne.x, 1)
  close(project(mercator, { lat: 0, lon: -180 })!.x, -1)
  close(ne.y, -1, 1e-6)
  const p = { lat: 41.5, lon: -73 }
  const back = unproject(mercator, project(mercator, p)!)!
  close(back.lat, p.lat)
  close(back.lon, p.lon)
  assert.equal(unproject(mercator, { x: 1.1, y: 0 }), undefined)
})

test("mercator recentering wraps longitude", () => {
  const q = project({ kind: "mercator", centerLon: 150 }, { lat: 0, lon: -170 })!
  close(q.x, 40 / 180)
})

test("azimuthal keeps distance and bearing from home", () => {
  for (const p of [
    { lat: 51.5, lon: -0.1 },
    { lat: -33.9, lon: 151.2 },
    { lat: 89.9, lon: 10 },
  ]) {
    const q = project(azimuthal, p)!
    const r = path(home, p)
    close(Math.hypot(q.x, q.y), r.distanceKm / (Math.PI * 6371.0088))
    const bearing = (Math.atan2(q.x, -q.y) * 180) / Math.PI
    close((bearing + 360) % 360, r.bearing!, 1e-6)
    const back = unproject(azimuthal, q)!
    close(back.lat, p.lat, 1e-6)
    close(back.lon, p.lon, 1e-6)
  }
  assert.deepEqual(project(azimuthal, home), { x: 0, y: 0 })
  assert.equal(unproject(azimuthal, { x: 0.8, y: 0.8 }), undefined)
})

test("azimuthal antipode has no single point and lines break near it", () => {
  const antipode = { lat: -home.lat, lon: home.lon + 180 }
  assert.equal(project(azimuthal, antipode), undefined)
  // A parallel through the antipode region is broken where it crosses the rim.
  const line: LatLon[] = []
  for (let lon = -180; lon <= 180; lon += 1) line.push({ lat: -home.lat, lon })
  assert.ok(projectLine(azimuthal, line).length >= 2)
})

test("azimuthal from a pole keeps meridians straight", () => {
  const polar: Projection = { kind: "azimuthal", home: { lat: 90, lon: 0 } }
  const a = project(polar, { lat: 45, lon: 0 })!
  const b = project(polar, { lat: 10, lon: 0 })!
  close(Math.atan2(a.x, a.y), Math.atan2(b.x, b.y))
  close(Math.hypot(a.x, a.y), 0.25)
})

test("lines split at the mercator edge", () => {
  const runs = projectLine(mercator, [
    { lat: 10, lon: 170 },
    { lat: 10, lon: 179 },
    { lat: 10, lon: -179 },
    { lat: 10, lon: -170 },
  ])
  assert.equal(runs.length, 2)
  assert.match(toPathData(runs, 100), /^M94\.44 -\d+\.\d+L99\.44 .*M-99\.44/)
})

test("graticule, maidenhead and rings", () => {
  assert.equal(graticule(30).length, 12 + 5)
  assert.equal(maidenheadLines(1).length, 19 + 17)
  const squares = maidenheadLines(2, { south: 40, west: -76, north: 44, east: -70 })
  assert.equal(squares.length, 4 + 5)
  const rings = rangeRings(home, [1000, 5000, 0, 30000])
  assert.equal(rings.length, 2)
  for (const p of rings[0]) close(path(home, p).distanceKm, 1000, 1e-6)
})

test("twilight levels", () => {
  assert.deepEqual([5, -1, -7, -13, -19].map(darkness), [0, 1, 2, 3, 4])
})

test("night shade covers polar night and leaves polar day clear", () => {
  const solstice = new Date("2026-06-21T12:00:00Z")
  const runs = nightShade(solstice, 5, 360)
  const at = (lat: number) => runs.filter((r) => r.south <= lat && r.north > lat)
  assert.equal(at(87).length, 0, "midnight sun near the north pole")
  const south = at(-87)
  assert.equal(south.length, 1)
  assert.deepEqual([south[0].west, south[0].east, south[0].level], [-180, 180, 4])
  // Noon at Greenwich: the equator is lit at 0° and dark at 180°.
  const eq = at(1)
  assert.ok(eq.every((r) => r.west >= 90 || r.east <= -90))
  assert.ok(nightShade(solstice, 5).every((r) => r.east - r.west <= 30))
})

test("projection choices need a home for the home-based views", () => {
  const none = projectionChoices(undefined)
  assert.deepEqual(
    none.map((c) => [c.id, c.projection?.kind, c.unavailable]),
    [
      ["mercator", "mercator", undefined],
      ["mercator-home", undefined, "Set a home locator first"],
      ["azimuthal", undefined, "Set a home locator first"],
    ],
  )
  assert.equal(projectionChoices({ lat: 95, lon: 0 })[2].projection, undefined)

  const pacific = { lat: -41.3, lon: 174.8 }
  const [flat, centred, azi] = projectionChoices(pacific)
  assert.equal(projectionChoiceId(flat.projection!), "mercator")
  assert.equal(projectionChoiceId(centred.projection!), "mercator-home")
  assert.equal(projectionChoiceId(azi.projection!), "azimuthal")
  // Centred on home, home sits in the middle and the date line no longer splits the Pacific.
  close(project(centred.projection!, pacific)!.x, 0, 1e-12)
  const across = projectLine(centred.projection!, [
    { lat: -20, lon: 170 },
    { lat: -20, lon: -170 },
  ])
  assert.equal(across.length, 1)
  // Home on the prime meridian still reads back as the home-centred choice.
  assert.equal(projectionChoiceId(projectionChoices({ lat: 51.5, lon: 0 })[1].projection!), "mercator-home")
})

test("dark strips follow the sun's edge, also over the poles", () => {
  const inside = (ring: readonly LatLon[], p: LatLon) => {
    let odd = false
    for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
      const [a, b] = [ring[i]!, ring[j]!]
      if (a.lat > p.lat !== b.lat > p.lat && p.lon < ((b.lon - a.lon) * (p.lat - a.lat)) / (b.lat - a.lat) + a.lon) odd = !odd
    }
    return odd
  }
  for (const when of [Date.UTC(2026, 11, 21, 3), Date.UTC(2026, 5, 21, 15, 20), Date.UTC(2026, 2, 20, 12)]) {
    const utc = new Date(when)
    for (const below of [0, -18]) {
      for (const edge of [-180, 10]) {
        const strips = darkStrips(utc, below, edge)
        for (let lat = -88.7; lat < 90; lat += 7.3) {
          for (let lon = edge + 1.3; lon < edge + 360; lon += 11.7) {
            const elevation = solarElevation({ lat, lon: normalizeLon(lon) }, utc)
            // The edge is straight inside a strip, so leave half a degree.
            if (Math.abs(elevation - below) < 0.5) continue
            const hits = strips.filter((s) => inside(s, { lat, lon })).length
            assert.equal(hits, elevation < below ? 1 : 0, `${utc.toISOString()} ${below} ${lat} ${lon} ${elevation}`)
          }
        }
      }
    }
  }
})

test("the night path covers exactly what is dark on both maps", () => {
  const odd = (d: string, q: { x: number; y: number }) => {
    let inside = false
    for (const part of d.split("Z").filter(Boolean)) {
      const ring = part.slice(1).split("L").map((s) => s.split(" ").map(Number) as [number, number])
      for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
        const [[ax, ay], [bx, by]] = [ring[i]!, ring[j]!]
        if (ay > q.y !== by > q.y && q.x < ((bx - ax) * (q.y - ay)) / (by - ay) + ax) inside = !inside
      }
    }
    return inside
  }
  const far: Projection = { kind: "azimuthal", home: { lat: -35, lon: 149 } }
  for (const projection of [mercator, { kind: "mercator", centerLon: 100.3 } as const, azimuthal, far]) {
    for (const when of [Date.UTC(2026, 11, 21, 3), Date.UTC(2026, 5, 21, 15, 20), Date.UTC(2026, 2, 20, 20)]) {
      const utc = new Date(when)
      for (const below of [0, -12]) {
        const d = darkPath(projection, utc, below, 1000)
        assert.ok(d.length < 120_000, `${d.length}`)
        for (let lat = -80; lat <= 80; lat += 11.3) {
          for (let lon = -179; lon < 180; lon += 23.3) {
            const elevation = solarElevation({ lat, lon }, utc)
            if (Math.abs(elevation - below) < 1) continue
            const q = project(projection, { lat, lon })!
            assert.equal(odd(d, { x: q.x * 1000, y: q.y * 1000 }), elevation < below, `${projection.kind} ${utc.toISOString()} ${below} ${lat} ${lon}`)
          }
        }
      }
    }
  }
})
