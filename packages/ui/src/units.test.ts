// SPDX-License-Identifier: GPL-2.0-or-later
import assert from "node:assert/strict"
import { test } from "node:test"
import { distanceText, heightText, orbitSpeedText, readUnits, speedText, temperatureText } from "./units.ts"

test("distances use the unit a person would", () => {
  assert.equal(distanceText(0.85, "metric"), "850 m")
  assert.equal(distanceText(0.9996, "metric"), "1 km")
  assert.equal(distanceText(4.23, "metric"), "4.2 km")
  assert.equal(distanceText(9.96, "metric"), "10 km")
  assert.equal(distanceText(1234.4, "metric"), "1,234 km")
  assert.equal(distanceText(0.3048, "imperial"), "1,000 ft")
  assert.equal(distanceText(1.609344, "imperial"), "1 mi")
  assert.equal(distanceText(1609.344, "imperial"), "1,000 mi")
  assert.equal(distanceText(0, "metric"), "0 m")
})

test("heights, speeds and temperatures", () => {
  assert.equal(heightText(304.8, "imperial"), "1,000 ft")
  assert.equal(heightText(120, "metric"), "120 m")
  assert.equal(speedText(160.9344, "imperial"), "100 mph")
  assert.equal(speedText(72.4, "metric"), "72 km/h")
  assert.equal(orbitSpeedText(7.451, "metric"), "7.45 km/s")
  assert.equal(orbitSpeedText(1.609344, "imperial"), "1.00 mi/s")
  assert.equal(temperatureText(100, "imperial"), "212 °F")
  assert.equal(temperatureText(-40, "imperial"), "-40 °F")
  assert.equal(temperatureText(21.46, "metric"), "21.5 °C")
})

test("anything unknown is metric", () => {
  assert.equal(readUnits("imperial"), "imperial")
  for (const other of [null, undefined, "", "metric", 1]) assert.equal(readUnits(other), "metric")
})
