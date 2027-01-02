import assert from "node:assert/strict"
import test from "node:test"
import { BEACON_CALLS, NCDXF, beaconKhz, beaconOn, nextTurnIn, whyStop } from "./src/beacons.ts"

const at = (time: string) => Date.parse(`2026-01-01T${time}Z`)

test("the turns are those of the published table", () => {
  const who = (time: string) => NCDXF.map((khz) => beaconOn(khz, at(time))).join(" ")
  assert.equal(BEACON_CALLS.length, 18)
  assert.equal(who("00:00:00"), "4U1UN YV5B OA4B LU4AA CS3B")
  assert.equal(who("00:00:40"), "ZL6B KH6RS W6WX VE8AT 4U1UN")
  assert.equal(who("00:02:59"), "YV5B OA4B LU4AA CS3B OH2B")
  assert.equal(beaconOn(14_060, at("00:00:00")), undefined)
})

test("a followed beacon is met on each band, one second early, and awaited on the first", () => {
  // W6WX starts on 14.100 at 00:20 and has 28.200 until 01:10.
  const bands = ["00:00:19", "00:00:28", "00:00:29", "00:00:39", "00:00:49", "00:00:59", "00:01:08", "00:01:09", "00:03:10"]
  assert.deepEqual(bands.map((t) => beaconKhz("W6WX", at(t))), [14_100, 14_100, 18_110, 21_150, 24_930, 28_200, 28_200, 14_100, 14_100])
  assert.equal(nextTurnIn(at("00:00:28")), 1_000)
  assert.equal(nextTurnIn(at("00:00:29")), 10_000)
})

test("the operator's tuning, sending and a lost radio end it", () => {
  const fine = { put: 14_100, at: 14_100.02, radio: true, sending: false }
  assert.equal(whyStop(fine), "")
  assert.equal(whyStop({ ...fine, put: null, at: 7_030 }), "")
  assert.match(whyStop({ ...fine, at: 14_060 }), /tuned elsewhere/)
  assert.match(whyStop({ ...fine, at: null }), /tuned elsewhere/)
  assert.match(whyStop({ ...fine, sending: true }), /transmit panel/)
  assert.match(whyStop({ ...fine, radio: false }), /no radio/)
})
