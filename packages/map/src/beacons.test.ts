import assert from "node:assert/strict"
import { test } from "node:test"

import { BEACONS, beaconMarks, beaconsNow } from "./beacons.ts"
import { parseLocator } from "./geo.ts"
import { locate } from "./stations.ts"

const at = (time: string) => Date.parse(`2026-01-01T${time}Z`)
const who = (time: string) => beaconsNow(at(time)).map((t) => t.beacon.call).join(" ")

test("the turns are those of the published table", () => {
  assert.equal(who("00:00:00"), "4U1UN YV5B OA4B LU4AA CS3B")
  assert.equal(who("00:00:09.999"), who("00:00:00"))
  assert.equal(who("00:00:40"), "ZL6B KH6RS W6WX VE8AT 4U1UN")
  assert.equal(who("00:02:50"), "YV5B OA4B LU4AA CS3B OH2B")
  assert.equal(who("17:03:00"), who("00:00:00"))
})

test("every beacon has a place of its own", () => {
  assert.equal(BEACONS.length, 18)
  assert.equal(new Set(BEACONS.map((b) => b.call)).size, 18)
  assert.equal(new Set(BEACONS.map((b) => parseLocator(b.locator)!.locator)).size, 18)
})

test("a mark says on which band it is that beacon's turn", () => {
  const sending = (band?: string) => beaconMarks(at("00:00:40"), band).filter((m) => m.text).map((m) => `${m.label} ${m.text} ${m.frequencyHz}`)
  assert.equal(beaconMarks(at("00:00:40")).length, 18)
  // A point is drawn as a mark. The square of six characters is too small to see.
  assert.ok(beaconMarks(at("00:00:40")).every((m) => locate(m).kind === "point"))
  assert.equal(sending().length, 5)
  assert.deepEqual(sending("15M"), ["W6WX 15m 21150000"])
  assert.deepEqual(beaconMarks(at("00:00:40"), "40m"), [])
})
