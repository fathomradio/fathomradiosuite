import assert from "node:assert/strict"
import { test } from "node:test"
import { solarPosition } from "@fathom/map/geo"
import { bodies, difference } from "./pointing.ts"

const utc = Date.UTC(2026, 5, 21, 15, 30) / 1000

test("the sun is overhead where it should be, and south of there at noon", () => {
  const { lat, lon } = solarPosition(new Date(utc * 1000)).subsolar
  assert.ok(bodies({ lat, lon }, utc).sun.elevation > 89.99)
  const { sun } = bodies({ lat: lat + 20, lon }, utc)
  assert.ok(Math.abs(sun.elevation - 70) < 0.01 && Math.abs(sun.azimuth - 180) < 0.01)
  assert.ok(bodies({ lat, lon: lon < -120 ? lon + 300 : lon - 60 }, utc).sun.azimuth < 90)
  assert.ok(bodies({ lat: -lat, lon: lon > 0 ? lon - 180 : lon + 180 }, utc).sun.elevation < -89.9)
})

test("what the antenna reads is compared around north too", () => {
  const sun = { azimuth: 359, elevation: 30 }
  assert.equal(difference({ azimuth: 2, elevation: 28.5 }, sun), "It reads 3.0° too far clockwise and 1.5° too low.")
  assert.equal(difference({ azimuth: 359, elevation: null }, sun), "It reads right in azimuth.")
  assert.equal(difference({ azimuth: 355, elevation: null }, { azimuth: 1, elevation: 0 }), "It reads 6.0° too far counterclockwise.")
  // A rotator that turns past north reads more than 360.
  assert.equal(difference({ azimuth: 365, elevation: null }, { azimuth: 4, elevation: 0 }), "It reads 1.0° too far clockwise.")
  assert.equal(difference({ azimuth: null, elevation: null }, sun), "")
})
