import assert from "node:assert/strict"
import { test } from "node:test"

import { pointRequest } from "./pointing.ts"
import { buildStationList, type MapObservation } from "./stations.ts"

const now = Date.UTC(2026, 11, 20, 15)
const home = { lat: 41.5, lon: -73 }
const obs = (o: Partial<MapObservation>): MapObservation => ({
  sourceId: "1",
  observedAt: now,
  layer: "spots",
  label: "K1ABC",
  ...o,
})

test("a point request carries the short or long path bearing", () => {
  const [row] = buildStationList([obs({ locator: "JO01" })], { home, now })
  const short = pointRequest(row, { requestId: "r1" })
  assert.ok("request" in short)
  assert.equal(short.request.target, "K1ABC JO01")
  assert.equal(short.request.azimuth_deg, Math.round(row.bearing! * 10) / 10)
  assert.ok(short.request.azimuth_deg > 30 && short.request.azimuth_deg < 70)
  assert.equal(short.request.long_path, undefined)
  const long = pointRequest(row, { requestId: "r2", longPath: true })
  assert.ok("request" in long)
  assert.equal(long.request.long_path, true)
  assert.ok(Math.abs(((long.request.azimuth_deg - short.request.azimuth_deg + 360) % 360) - 180) < 0.2)
})

test("a point request needs a home, a location and a single bearing", () => {
  const [noHome] = buildStationList([obs({ locator: "JO01" })], { now })
  assert.deepEqual(pointRequest(noHome, { requestId: "r" }), { unavailable: "Set a home locator first" })
  const [nowhere] = buildStationList([obs({})], { home, now })
  assert.deepEqual(pointRequest(nowhere, { requestId: "r" }), { unavailable: "No position for this item" })
  const [atHome] = buildStationList([obs({ position: home })], { home, now })
  assert.deepEqual(pointRequest(atHome, { requestId: "r" }), { unavailable: "The target is at home" })
  const [antipode] = buildStationList([obs({ position: { lat: -41.5, lon: 107 } })], { home, now })
  assert.deepEqual(pointRequest(antipode, { requestId: "r" }), { unavailable: "No single bearing to the antipode" })
  const [fromPole] = buildStationList([obs({ locator: "JO01" })], { home: { lat: 90, lon: 0 }, now })
  assert.deepEqual(pointRequest(fromPole, { requestId: "r" }), { unavailable: "Bearings are not defined from a pole" })
  const [blank] = buildStationList([obs({ locator: "JO01" })], { home, now })
  assert.deepEqual(pointRequest(blank, { requestId: " " }), { unavailable: "Missing request id" })
})
