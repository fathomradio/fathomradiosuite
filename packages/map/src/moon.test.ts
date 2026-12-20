import assert from "node:assert/strict"
import { test } from "node:test"
import { EARTH_RADIUS_KM, centralAngle, destination, path } from "./geo.ts"
import { lunarLook, lunarPosition } from "./moon.ts"

const close = (actual: number, expected: number, tolerance: number, what: string) =>
  assert.ok(Math.abs(actual - expected) <= tolerance, `${what}: ${actual} vs ${expected}`)

test("matches Meeus example 47.a", () => {
  // 1992 April 12, 0h TD. Meeus gives λ 133.162655°, β −3.229126°,
  // Δ 368409.7 km, and apparent α 134.688470°, δ 13.768368° (with nutation,
  // which this leaves out: about 0.005°). The terms left out bound the
  // error at 0.023° and 51 km.
  const moon = lunarPosition(new Date(Date.UTC(1992, 3, 12)))
  close(moon.eclipticLon, 133.162655, 0.023, "longitude")
  close(moon.eclipticLat, -3.229126, 0.023, "latitude")
  close(moon.distanceKm, 368409.7, 51, "distance")
  close(moon.rightAscension, 134.68847, 0.03, "right ascension")
  close(moon.declination, 13.768368, 0.03, "declination")
  assert.equal(moon.sublunar.lat, moon.declination)
})

test("the Moon is overhead at the sublunar point and stays in range", () => {
  for (let day = 0; day < 30; day += 0.37) {
    const utc = new Date(Date.UTC(2026, 11, 1) + day * 86_400_000)
    const moon = lunarPosition(utc)
    assert.ok(Math.abs(moon.declination) < 29, `${moon.declination}`)
    assert.ok(moon.distanceKm > 356_000 && moon.distanceKm < 407_000, `${moon.distanceKm}`)
    const look = lunarLook(moon.sublunar, utc)
    close(look.elevation, 90, 1e-6, "elevation overhead")
    close(look.rangeKm, moon.distanceKm - EARTH_RADIUS_KM, 1e-6, "range overhead")
  }
})

test("parallax, azimuth and warnings from home", () => {
  const utc = new Date(Date.UTC(2026, 11, 20, 15))
  const { sublunar, distanceKm } = lunarPosition(utc)
  // 90° of arc away the Moon's centre sits about a degree below the
  // horizon: the line of sight from there runs parallel to the Moon's
  // direction from the Earth's centre, one Earth radius lower.
  const side = destination(sublunar, 270, (Math.PI / 2) * EARTH_RADIUS_KM)
  close(centralAngle(side, sublunar) / (Math.PI / 180), 90, 1e-9, "arc")
  const edge = lunarLook(side, utc)
  close(edge.elevation, -Math.atan(EARTH_RADIUS_KM / distanceKm) / (Math.PI / 180), 1e-6, "parallax")
  assert.equal(edge.belowHorizon, true)
  assert.equal(edge.low, false)
  // The Moon lies along the great circle toward the sublunar point.
  close(edge.azimuth, path(side, sublunar).bearing!, 1e-6, "azimuth toward the sublunar point")

  // 85° away: above the horizon but low, and toward the sublunar point.
  const south = destination(sublunar, 180, ((85 * Math.PI) / 180) * EARTH_RADIUS_KM)
  const look = lunarLook(south, utc)
  assert.ok(look.elevation > 0 && look.elevation < 10, `${look.elevation}`)
  assert.equal(look.low, true)
  assert.equal(look.belowHorizon, false)
  close(look.azimuth, path(south, sublunar).bearing!, 1e-6, "azimuth toward the sublunar point")
  assert.equal(lunarLook(south, utc, 3).low, false)

  assert.throws(() => lunarLook({ lat: 91, lon: 0 }, utc), RangeError)
  assert.throws(() => lunarPosition(new Date(Number.NaN)), RangeError)
})
