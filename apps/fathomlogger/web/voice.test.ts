import assert from "node:assert/strict"
import { test } from "node:test"

import { clipLine, clipsOf, heardIn, levelWords, meter, operatorKey, secondsSince, type Clip } from "./voice.ts"

const clip: Clip = { id: "1", atMs: Date.UTC(2026, 11, 23, 14, 12), seconds: 24.2, freqHz: 14_250_000, mode: "SSB", call: "K1ABC", contact: 7, keep: false, text: "" }

test("a level is judged in words", () => {
  const l = (peakDb: number, clipped = 0) => levelWords({ peakDb, meanDb: peakDb - 12, clipped })
  assert.ok(l(-12).ok)
  assert.match(l(-12, 3).text, /cut off/)
  assert.match(l(-55).text, /quiet/)
  assert.match(l(-1).text, /Close/)
  assert.equal(l(-120).text, "Silent")
  assert.deepEqual([meter(-120), meter(-30), meter(3)], [0, 0.5, 1])
})

test("a recording belongs to its contact only near its day", () => {
  assert.equal(clipsOf([clip], { id: 7, date: "2026-12-23" }).length, 1)
  assert.equal(clipsOf([clip], { id: 7, date: "2025-01-02" }).length, 0, "another log's number 7")
  assert.equal(clipsOf([clip], { id: 8, date: "2026-12-23" }).length, 0)
  assert.equal(clipLine(clip), "2026-12-23 1412 · K1ABC · 14.25 SSB · 24 s")
  assert.equal(operatorKey("k1abc/p"), "K1ABC-P")
})

test("a contact keeps its own length, within what is remembered", () => {
  assert.equal(secondsSince(undefined, 0, 5), 60)
  assert.equal(secondsSince(0, 45_000, 5), 60)
  assert.equal(secondsSince(0, 900_000, 5), 300)
})

test("calls, a report and numbers are found in what was written down", () => {
  assert.deepEqual(heardIn("CQ contest, kilo one alfa bravo charlie, kilo one alpha bravo Charlie."), { calls: ["K1ABC"], report: null, numbers: [] })
  assert.deepEqual(heardIn("Kilo One Alfa Bravo Charlie Kilo One Alfa Bravo Charlie").calls, ["K1ABC"])
  assert.deepEqual(heardIn("November zero Charlie Alfa Lima Lima portable, you are five nine zero five").calls, ["N0CALL/P"])
  assert.deepEqual(heardIn("you are five nine zero five"), { calls: [], report: "59", numbers: ["05"] })
  assert.deepEqual(heardIn("K1ABC 59 number 123, thanks"), { calls: ["K1ABC"], report: "59", numbers: ["123"] })
  assert.deepEqual(heardIn("I have a nice day in India"), { calls: [], report: null, numbers: [] })
  assert.deepEqual(heardIn("Whiskey 1 Alfa Mike X-ray Yankee").calls, ["W1AMXY"])
})
