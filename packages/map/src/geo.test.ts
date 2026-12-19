import assert from "node:assert/strict"
import { test } from "node:test"

import {
  EARTH_RADIUS_KM,
  centralAngle,
  destination,
  greatCirclePath,
  isDaylight,
  isLocator,
  normalizeLon,
  parseLocator,
  path,
  solarElevation,
  solarPosition,
  splitAtAntimeridian,
  terminator,
  toLocator,
  type LatLon,
} from "./geo.ts"

const close = (actual: number, expected: number, tolerance: number, message?: string) =>
  assert.ok(Math.abs(actual - expected) <= tolerance, `${message ?? ""} ${actual} is not within ${tolerance} of ${expected}`)

const QUARTER_KM = (Math.PI / 2) * EARTH_RADIUS_KM

test("a four character locator is a 2° by 1° area", () => {
  const cell = parseLocator("FN31")!
  assert.equal(cell.locator, "FN31")
  assert.equal(cell.pairs, 2)
  assert.deepEqual(cell.bounds, { south: 41, west: -74, north: 42, east: -72 })
  assert.deepEqual(cell.center, { lat: 41.5, lon: -73 })
  assert.equal(cell.width, 2)
  assert.equal(cell.height, 1)
})

test("subsquares and extended squares narrow the cell and normalize case", () => {
  const six = parseLocator("fn31PR")!
  assert.equal(six.locator, "FN31pr")
  close(six.bounds.west, -74 + 15 / 12, 1e-12)
  close(six.bounds.south, 41 + 17 / 24, 1e-12)
  close(six.center.lon, -74 + 15 / 12 + 1 / 24, 1e-12)
  close(six.center.lat, 41 + 17 / 24 + 1 / 48, 1e-12)

  const eight = parseLocator("FN31pr45")!
  assert.equal(eight.locator, "FN31pr45")
  assert.equal(eight.pairs, 4)
  close(eight.width, 1 / 120, 1e-15)
  close(eight.height, 1 / 240, 1e-15)
  close(eight.bounds.west, six.bounds.west + 4 / 120, 1e-12)
  close(eight.bounds.south, six.bounds.south + 5 / 240, 1e-12)
})

test("the corner cells reach the poles and the antimeridian", () => {
  const sw = parseLocator("AA00aa")!
  assert.equal(sw.bounds.south, -90)
  assert.equal(sw.bounds.west, -180)
  const ne = parseLocator("RR99xx")!
  close(ne.bounds.north, 90, 1e-12)
  close(ne.bounds.east, 180, 1e-12)
})

test("invalid locators and callsigns are rejected", () => {
  for (const text of ["", "F", "FN3", "SA00", "FS31", "FN3A", "FN31yy", "FN31pr4", "FN31prAB", "FN31pr4500", "K1ABC", "N0CALL", "FN 31"]) {
    assert.equal(parseLocator(text), undefined, text)
    assert.equal(isLocator(text), false, text)
  }
  assert.equal(isLocator(" FN31 "), true)
})

test("a position maps back to the cell that contains it", () => {
  for (const text of ["FN31", "FN31pr", "FN31pr45", "AA00aa", "RR99xx", "JJ00aa", "AR09ax"]) {
    const cell = parseLocator(text)!
    const pairs = (text.length / 2) as 1 | 2 | 3 | 4
    assert.equal(toLocator(cell.center, pairs), cell.locator, text)
  }
  assert.equal(toLocator({ lat: 0, lon: 0 }), "JJ00aa")
  assert.equal(toLocator({ lat: -90, lon: -180 }, 4), "AA00aa00")
  // The north pole is the top row; 180° E is the same meridian as 180° W.
  assert.equal(toLocator({ lat: 90, lon: 180 }), "AR09ax")
  assert.equal(toLocator({ lat: 41.5, lon: -73 }, 1), "FN")
  assert.throws(() => toLocator({ lat: 91, lon: 0 }))
  assert.throws(() => toLocator({ lat: Number.NaN, lon: 0 }))
})

test("longitudes wrap into [-180, 180)", () => {
  assert.equal(normalizeLon(180), -180)
  assert.equal(normalizeLon(190), -170)
  assert.equal(normalizeLon(-190), 170)
  assert.equal(normalizeLon(720), 0)
  assert.equal(normalizeLon(-0), 0)
})

test("a quarter of the equator is 90° east with the reciprocal long path", () => {
  const result = path({ lat: 0, lon: 0 }, { lat: 0, lon: 90 })
  close(result.distanceKm, QUARTER_KM, 1e-6)
  close(result.longPathKm, 3 * QUARTER_KM, 1e-6)
  close(result.bearing!, 90, 1e-9)
  close(result.longPathBearing!, 270, 1e-9)
  assert.equal(result.undefinedReason, undefined)
  close(path({ lat: 0, lon: 0 }, { lat: 90, lon: 0 }).bearing!, 0, 1e-9)
  close(path({ lat: 0, lon: 0 }, { lat: 0, lon: -90 }).bearing!, 270, 1e-9)
  close(path({ lat: 0, lon: 0 }, { lat: -45, lon: 0 }).bearing!, 180, 1e-9)
})

test("distance is symmetric and matches the known angle", () => {
  const a = { lat: 41.5, lon: -73 }
  const b = { lat: -33.9, lon: 151.2 }
  close(path(a, b).distanceKm, path(b, a).distanceKm, 1e-9)
  // 60° of arc along a meridian.
  close(centralAngle({ lat: -30, lon: 10 }, { lat: 30, lon: 10 }), Math.PI / 3, 1e-12)
})

test("coincident points, antipodes and a polar origin have no bearing", () => {
  const here = path({ lat: 41.5, lon: -73 }, { lat: 41.5, lon: -73 })
  assert.equal(here.undefinedReason, "coincident")
  assert.equal(here.bearing, undefined)
  assert.equal(here.distanceKm, 0)

  const antipode = path({ lat: 10, lon: 20 }, { lat: -10, lon: -160 })
  assert.equal(antipode.undefinedReason, "antipodal")
  close(antipode.distanceKm, 2 * QUARTER_KM, 1e-6)

  const pole = path({ lat: 90, lon: 0 }, { lat: 0, lon: 45 })
  assert.equal(pole.undefinedReason, "origin-at-pole")
  close(pole.distanceKm, QUARTER_KM, 1e-6)

  // Toward a pole is fine: due north.
  close(path({ lat: 10, lon: 30 }, { lat: 90, lon: 0 }).bearing!, 0, 1e-9)
})

test("a short path over the antimeridian is split into two drawable lines", () => {
  const from = { lat: 0, lon: 170 }
  const to = { lat: 0, lon: -170 }
  const result = path(from, to)
  close(result.distanceKm, (20 / 360) * 2 * Math.PI * EARTH_RADIUS_KM, 1e-6)
  close(result.bearing!, 90, 1e-9)
  const lines = greatCirclePath(from, to, { stepKm: 200 })!
  assert.equal(lines.length, 2)
  const [west, east] = lines as [LatLon[], LatLon[]]
  assert.deepEqual(west[0], { lat: 0, lon: 170 })
  assert.equal(west.at(-1)!.lon, 180)
  assert.equal(east[0]!.lon, -180)
  close(west.at(-1)!.lat, 0, 1e-9)
  assert.deepEqual(east.at(-1), { lat: 0, lon: -170 })
  for (const line of lines) {
    for (let i = 1; i < line.length; i++) assert.ok(Math.abs(line[i]!.lon - line[i - 1]!.lon) <= 180)
  }
})

test("the long path runs the other way round and ends at the station", () => {
  const from = { lat: 0, lon: 0 }
  const to = { lat: 0, lon: 90 }
  const lines = greatCirclePath(from, to, { long: true, stepKm: 250 })!
  // Westward from 0° through 180° to 90° E: one break at the antimeridian.
  assert.equal(lines.length, 2)
  assert.ok(lines[0]![1]!.lon < 0, "first step heads west")
  assert.deepEqual(lines.at(-1)!.at(-1), { lat: 0, lon: 90 })
  let total = 0
  for (const line of lines) for (let i = 1; i < line.length; i++) total += centralAngle(line[i - 1]!, line[i]!)
  close(total * EARTH_RADIUS_KM, 3 * QUARTER_KM, 1e-3)
})

test("no path is drawn between coincident or antipodal points", () => {
  assert.equal(greatCirclePath({ lat: 1, lon: 1 }, { lat: 1, lon: 1 }), undefined)
  assert.equal(greatCirclePath({ lat: 0, lon: 0 }, { lat: 0, lon: 180 }), undefined)
})

test("splitting leaves a line that does not cross alone", () => {
  const line = [{ lat: 0, lon: -10 }, { lat: 5, lon: 10 }]
  assert.deepEqual(splitAtAntimeridian(line), [line])
  const westward = splitAtAntimeridian([{ lat: 10, lon: -179 }, { lat: 20, lon: 179 }])
  assert.deepEqual(westward, [
    [{ lat: 10, lon: -179 }, { lat: 15, lon: -180 }],
    [{ lat: 15, lon: 180 }, { lat: 20, lon: 179 }],
  ])
})

test("destination inverts range and bearing", () => {
  const from = { lat: 41.5, lon: -73 }
  const to = destination(from, 47, 5000)
  const back = path(from, to)
  close(back.distanceKm, 5000, 1e-6)
  close(back.bearing!, 47, 1e-9)
  const wrapped = destination({ lat: 0, lon: 179 }, 90, 222.39)
  assert.ok(wrapped.lon < -178.9 && wrapped.lon > -179.1)
})

test("the subsolar point follows the season and the clock", () => {
  const june = solarPosition(new Date("2026-06-21T12:00:00Z"))
  close(june.declination, 23.44, 0.15, "June declination")
  close(june.subsolar.lon, 0, 1, "noon at Greenwich")
  const december = solarPosition(new Date("2026-12-21T12:00:00Z"))
  close(december.declination, -23.44, 0.15, "December declination")
  const march = solarPosition(new Date("2026-03-20T15:00:00Z"))
  close(march.declination, 0, 0.05, "equinox declination")
  // Six hours later the sun is 90° further west, give or take the equation of time.
  const later = solarPosition(new Date("2026-06-21T18:00:00Z"))
  close(later.subsolar.lon, -90, 1)
  assert.throws(() => solarPosition(new Date("not a date")))
})

test("polar day and polar night need no sunrise", () => {
  const solstice = new Date("2026-06-21T00:00:00Z")
  // Midnight at Greenwich, yet the sun stays up at 80° N on both sides.
  assert.equal(isDaylight({ lat: 80, lon: 0 }, solstice), true)
  assert.equal(isDaylight({ lat: 80, lon: 180 }, solstice), true)
  assert.equal(isDaylight({ lat: -80, lon: 180 }, solstice), false)
  assert.equal(isDaylight({ lat: 0, lon: 0 }, solstice), false)
  assert.equal(isDaylight({ lat: 0, lon: 180 }, solstice), true)
  close(solarElevation({ lat: 90, lon: 0 }, solstice), solarPosition(solstice).declination, 1e-9)
})

test("every terminator point has the sun on the horizon", () => {
  for (const when of ["2026-03-20T15:00:00Z", "2026-06-21T05:30:00Z", "2026-12-21T21:15:00Z"]) {
    const utc = new Date(when)
    const lines = terminator(utc, { points: 180 })
    assert.ok(lines.length >= 1, when)
    for (const line of lines) {
      // Crossing points inserted at ±180° are interpolated, not on the curve.
      for (const p of line) if (Math.abs(p.lon) !== 180) close(solarElevation(p, utc), 0, 1e-6, when)
      for (let i = 1; i < line.length; i++) assert.ok(Math.abs(line[i]!.lon - line[i - 1]!.lon) <= 180, when)
    }
  }
})

test("in polar day the terminator stays clear of the pole", () => {
  const utc = new Date("2026-06-21T12:00:00Z")
  const decl = solarPosition(utc).declination
  const lats = terminator(utc, { points: 720 }).flat().map((p) => p.lat)
  close(Math.max(...lats), 90 - decl, 0.05)
  close(Math.min(...lats), -(90 - decl), 0.05)
  const civil = terminator(utc, { elevation: -6, points: 360 })
  for (const p of civil.flat()) if (Math.abs(p.lon) !== 180) close(solarElevation(p, utc), -6, 1e-6)
})
