import assert from "node:assert/strict"
import { test } from "node:test"

import { modeChange } from "./settings.ts"
import type { RadioView } from "./api.ts"
import { heardOn, bandsOf, dialText, drop, modeFor, placeAt, placesFor, planMode, put, readPlan, rigMode, savePlan, USUAL, whyNot, type Place } from "./plan.ts"

const place: Place = { id: "x", mode: "ft8", hz: 14_090_000, rig: "USB", region: "", note: "test", main: false }

test("the usual plan can be kept and has one main place for each band and mode", () => {
  assert.equal(new Set(USUAL.map((p) => p.id)).size, USUAL.length)
  assert.ok(USUAL.every((p) => whyNot(p) === null))
  const navtex = USUAL.filter((p) => p.mode === "navtex").map((p) => p.hz + modeChange("navtex").centerHz!)
  assert.deepEqual(navtex, [490_000, 518_000, 4_209_500], "the channel is where the receiver looks")
  let text = ""
  const store = { getItem: () => text || null, setItem: (_: string, v: string) => void (text = v) }
  assert.equal(readPlan(store), USUAL, "nothing kept")
  savePlan(USUAL, store)
  assert.deepEqual(readPlan(store), USUAL)
})

test("a new main place takes over, and only on its band", () => {
  const plan = put(USUAL, { ...place, main: true })
  const mains = plan.filter((p) => p.mode === "ft8" && p.main && p.hz > 14e6 && p.hz < 14.35e6)
  assert.deepEqual(mains.map((p) => [p.id, p.own]), [["x", true]])
  assert.equal(plan.find((p) => p.hz === 7_074_000)!.own, undefined)
  assert.equal(drop(plan, "x").length, USUAL.length)
  assert.equal(put(plan, { ...place, note: "again" }).length, plan.length, "changed, not added")
})

test("the dial stays where the mode is at home, else the band's first place, else the closest", () => {
  const ft8 = placesFor(USUAL, "ft8", "")
  assert.equal(placeAt(ft8, 14_074_000).here?.hz, 14_074_000)
  assert.equal(placeAt(ft8, 14_074_000).go, null)
  assert.equal(placeAt(ft8, 14_020_000).go?.hz, 14_074_000)
  assert.equal(placeAt(ft8, 15_000_000).go?.hz, 14_074_000, "outside the bands")
  assert.equal(placeAt(put(USUAL, { ...place, main: true }).filter((p) => p.mode === "ft8"), 14_020_000).go?.hz, 14_090_000)
  assert.deepEqual(placeAt(ft8, 0), { here: null, go: null }, "the dial is not known")
  assert.deepEqual(placeAt([], 14_020_000), { here: null, go: null })
})

test("a region leaves out the places of the others", () => {
  assert.deepEqual(placesFor(USUAL, "packet", "1").map((p) => p.hz), [144_800_000])
  assert.deepEqual(placesFor(USUAL, "packet", "").map((p) => p.hz), [144_390_000, 144_800_000])
  assert.deepEqual(bandsOf(placesFor(USUAL, "psk", "1")).find((b) => b.band === "40m")!.place.hz, 7_070_000)
  assert.equal(bandsOf(placesFor(USUAL, "navtex", "")).length, 3)
})

test("receiver modes find their plan", () => {
  assert.deepEqual(["find_psk", "qpsk63", "rtty-45", "find_rtty", "packet-300", "ft4", "wspr", "pocsag", "sitor-b", "hell", "hell-smt", "thor-11", "contestia-8-250", "mt63-2000-long", "find_tones"].map(planMode), ["psk", "psk", "rtty", "rtty", "hf", "ft4", "wspr", undefined, undefined, "hell", "hell", "tones", "tones", "tones", "tones"])
})

test("a radio on the data input of the right sideband is left alone", () => {
  assert.equal(rigMode("USB", "PKTUSB"), null)
  assert.equal(rigMode("USB", "USB-D"), null)
  assert.equal(rigMode("USB", "CW"), "USB")
  assert.equal(rigMode("", "CW"), null)
})

test("damaged entries are left out", () => {
  const read = (v: unknown) => readPlan({ getItem: () => JSON.stringify(v) })
  assert.equal(read({}), USUAL)
  assert.deepEqual(read([null, 1, { ...place, hz: 1.5 }, { ...place, mode: "x" }, { ...place, rig: "USB\n" }]), [])
  const twice = read([{ ...place, main: true }, { ...place, id: "y", hz: 14_100_000, main: true }, { ...place, note: "same id" }])
  assert.deepEqual(twice.map((p) => [p.id, p.main]), [["x", true], ["y", false]])
  assert.equal(readPlan({ getItem: () => "[" }), USUAL)
})

test("the dial reads as radios show it", () => {
  assert.equal(dialText(14_074_000), "14.074.000")
  assert.equal(dialText(517_000), "0.517.000")
  assert.equal(dialText(1_296_200_000), "1296.200.000")
})

test("the dial says which mode is read, unless it says nothing or two things", () => {
  assert.equal(modeFor(USUAL, "", 14_074_000, "find_psk"), "ft8")
  assert.equal(modeFor(USUAL, "", 14_080_003, "ft8"), null)
  assert.equal(modeFor(USUAL, "", 14_070_000, "ft8"), "find_psk")
  assert.equal(modeFor(USUAL, "", 14_078_000, "ft8"), "js8-normal")
  assert.equal(modeFor(USUAL, "", 14_078_000, "js8-fast"), null)
  // One that belongs there already stays.
  assert.equal(modeFor(USUAL, "", 14_070_000, "qpsk63"), null)
  assert.equal(modeFor(USUAL, "", 14_100_000, "ft8"), null)
  // FT8 and PSK share this one.
  assert.equal(modeFor(USUAL, "", 18_100_000, "sstv"), null)
  assert.equal(modeFor(USUAL, "2", 144_800_000, "ft8"), null)
  assert.equal(modeFor(USUAL, "1", 144_800_000, "ft8"), "packet-1200")
})

test("the second dial takes the place of the first only where it is asked for, and never the other way", () => {
  const first: RadioView = { connected: true, hz: 14_074_000, mode: "USB", stale: false, why: null, wanted: null, picked: null, contest: null, second: { vfo: "VFOB", hz: 7_040_000, mode: "LSB", problem: null }, events: [], markers: [] }
  assert.equal(heardOn(first, false), first)
  assert.equal(heardOn(null, true), null)
  const seen = heardOn(first, true)!
  assert.deepEqual([seen.hz, seen.mode, seen.stale, seen.why], [7_040_000, "LSB", false, null])
  const broken = heardOn({ ...first, second: { ...first.second!, problem: "no answer" } }, true)!
  assert.deepEqual([broken.hz, broken.stale, broken.why], [0, true, "no answer"])
  const gone = heardOn({ ...first, second: null }, true)!
  assert.deepEqual([gone.connected, gone.hz], [false, 0])
  assert.match(gone.why!, /second dial/)
})
