import { test } from "node:test"
import assert from "node:assert/strict"
import { airHz, isIdentity, NO_MAP, ppmFrom, radioHz } from "./src/dial-map.ts"

test("no map leaves the dial alone", () => {
  assert.equal(airHz(14_025_000, NO_MAP), 14_025_000)
  assert.equal(radioHz(14_025_000, NO_MAP), 14_025_000)
  assert.ok(isIdentity(NO_MAP))
})

test("a 2 m transverter on a 28 MHz IF", () => {
  const map = { transverterKhz: 116_000, ppm: 0 }
  assert.equal(airHz(28_050_000, map), 144_050_000)
  assert.equal(radioHz(144_050_000, map), 28_050_000)
  assert.ok(!isIdentity(map))
})

test("calibration round trips", () => {
  const map = { transverterKhz: 116_000, ppm: -1.5 }
  const air = airHz(28_050_000, map)
  assert.ok(Math.abs(air - 144_049_783.9) < 1)
  assert.ok(Math.abs(radioHz(air, map) - 28_050_000) < 1e-3)
})

test("ppmFrom makes a known signal read right", () => {
  // WWV heard 20 Hz low on 10 MHz: the radio reads 2 ppm low.
  const ppm = ppmFrom(9_999_980, 10_000_000)
  assert.equal(ppm, 2)
  assert.ok(Math.abs(airHz(9_999_980, { transverterKhz: 0, ppm }) - 10_000_000) < 0.01)
  // Calibrating again from an already-corrected reading refines, not stacks.
  const heard = airHz(9_999_980, { transverterKhz: 0, ppm: 1 })
  assert.equal(ppmFrom(heard, 10_000_000, 1), 2)
  // Nonsense input keeps what was there.
  assert.equal(ppmFrom(0, 10_000_000, 3), 3)
})
