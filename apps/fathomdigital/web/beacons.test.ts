import assert from "node:assert/strict"
import { test } from "node:test"

import type { Message } from "./api.ts"
import { awayText, bandThen, beaconLine, beaconOf, hearBeacons, latest, NO_BEACONS, ownBeacon, readBeacons, saveBeacons, wattsText } from "./beacons.ts"
import { homeOf } from "./stations.ts"

const said = (text: string, snr_db = -20): Message => ({ id: 1, text, snr_db, dt_s: 1, freq_hz: 1498, drift_hz: -1, quality: 0.5, early: false, subtracted: false, guessed: false, focused: false, assumed: false, combined: false })
const MIN = 60_000

test("a message is a call, a square and a power", () => {
  assert.deepEqual(beaconOf("K1ABC FN31 37"), { call: "K1ABC", grid: "FN31", dbm: 37 })
  assert.deepEqual(beaconOf("PJ4/K1ABC 37"), { call: "PJ4/K1ABC", grid: "", dbm: 37 })
  assert.deepEqual(beaconOf("<PJ4/K1ABC> FN31AB 0"), { call: "PJ4/K1ABC", grid: "FN31AB", dbm: 0 })
  assert.equal(beaconOf("CQ K1ABC FN31"), null)
  assert.equal(beaconOf("K1ABC 37"), null)
  assert.equal(ownBeacon(" k1abc", "fn31ab ", 37), "K1ABC FN31 37")
  assert.equal(ownBeacon("k1abc/p", "fn31ab", 37), "K1ABC/P 37")
  assert.deepEqual([0, 3, 7, 10, 23, 30, 33, 37, 40, 43, 50, 60].map(wattsText), ["1 mW", "2 mW", "5 mW", "10 mW", "200 mW", "1 W", "2 W", "5 W", "10 W", "20 W", "100 W", "1 kW"])
})

test("the distance is from our own square, in the chosen units", () => {
  assert.equal(awayText(undefined, "FN31", "metric"), null)
  assert.equal(awayText(homeOf("FN31"), "FN31", "metric"), "here")
  // One square further north is one degree.
  assert.equal(awayText(homeOf("FN31"), "FN32", "metric"), "111 km")
  assert.equal(awayText(homeOf("FN31"), "FN32", "imperial"), "69 mi")
})

test("the latest from each station stays, for each band", () => {
  let all = hearBeacons(NO_BEACONS, [said("K1ABC FN31 37"), said("K1ABD FN31 23")], 0, "20m", false)
  all = hearBeacons(all, [said("K1ABC FN31 37", -9)], 2 * MIN, "40m", false)
  all = hearBeacons(all, [said("K1ABC FN31 30", -5), said("K1ABC FN31 30", -25)], 4 * MIN, "20m", false)
  assert.deepEqual(latest(all, 5 * MIN).map((b) => [b.call, b.band, b.snrDb, b.dbm, b.times]), [["K1ABC", "20m", -5, 30, 2], ["K1ABC", "40m", -9, 37, 1], ["K1ABD", "20m", -20, 23, 1]])
  assert.equal(latest(all, 24 * 60 * MIN + 1).length, 2)
  assert.equal(beaconLine(latest(all, 0)[2]!, homeOf("FN32"), "metric"), "1970-01-01 00:00  20m  -20 dB  -1.0 Hz drift  K1ABD  FN31  200 mW  111 km")
})

test("a station keeps the square of its other message", () => {
  const heard = (all: typeof NO_BEACONS, text: string, atMs: number) => hearBeacons(all, [said(text)], atMs, "20m", false)
  const list = (all: typeof NO_BEACONS) => latest(all, 9 * MIN).map((b) => [b.call, b.grid, b.times])
  let all = heard(NO_BEACONS, "<...> FN31AB 37", 0)
  assert.deepEqual(list(all), [])
  all = heard(heard(all, "K1ABC/P 37", 2 * MIN), "<K1ABC/P> FN31AB 37", 4 * MIN)
  assert.deepEqual(list(all), [["K1ABC/P", "FN31AB", 2]])
  all = heard(all, "K1ABC/P 37", 6 * MIN)
  assert.deepEqual(list(all), [["K1ABC/P", "FN31AB", 3]])
  all = heard(all, "<K1ABC/P> FN42CD 37", 8 * MIN)
  assert.deepEqual(list(all), [["K1ABC/P", "FN42CD", 4]])
})

test("a recording does not replace what was heard on the air, and is not kept", () => {
  let all = hearBeacons(NO_BEACONS, [said("K1ABC FN31 37")], MIN, null, false)
  all = hearBeacons(all, [said("K1ABC FN31 37")], 3 * MIN, null, true)
  assert.equal(all.size, 2)
  let text = ""
  saveBeacons(all, 4 * MIN, { setItem: (_, value) => void (text = value) })
  const again = readBeacons(4 * MIN, { getItem: () => text })
  assert.deepEqual([...again.values()].map((b) => b.atMs), [MIN])
  assert.equal(readBeacons(25 * 60 * MIN, { getItem: () => text }).size, 0)
  assert.equal(readBeacons(0, { getItem: () => '[["x", {"call": 1}], 5]' }).size, 0)
  assert.equal(readBeacons(0, { getItem: () => "{" }).size, 0)
})

test("a message has a band only when the dial stayed on it", () => {
  const dials = [{ hz: null, sinceMs: 0 }, { hz: 14_095_600, sinceMs: 10 }, { hz: 14_095_700, sinceMs: 200 }, { hz: 7_038_600, sinceMs: 400 }, { hz: null, sinceMs: 600 }]
  assert.equal(bandThen(dials, 100, 300), "20m")
  assert.equal(bandThen(dials, 300, 390), "20m")
  assert.equal(bandThen(dials, 300, 410), null)
  assert.equal(bandThen(dials, 450, 590), "40m")
  assert.equal(bandThen(dials, 700, 900), null)
  assert.equal(bandThen([{ hz: 5_000_000, sinceMs: 0 }], 1, 2), null)
  assert.equal(bandThen([], 1, 2), null)
})
