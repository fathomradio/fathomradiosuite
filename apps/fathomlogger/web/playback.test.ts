import assert from "node:assert/strict"
import test from "node:test"

import type { Stay } from "./api.ts"
import { countsAt, dayName, dayStart, nextNews, oldestDay, presentAt, stepped } from "./playback.ts"

const MIN = 60_000
const START = dayStart("2026-12-17")
const stay = (call: string, from: number, to: number, over: Partial<Stay> = {}): Stay => ({
  call, mhz: "14.025", band: "20M", mode: "CW", source: "cluster", reporter: "W1AMXY", firstMs: START + from * MIN, lastMs: START + to * MIN, ...over,
})
const day = [
  stay("K1ABC", 10, 20),
  stay("K1ABD", 12, 12, { source: "suite" }),
  stay("K1ABC", 600, 601, { band: "40M", mhz: "7.03" }),
]
const calls = (minute: number, band = "") => presentAt(day, START + minute * MIN, band).map((s) => s.call).join(" ")

test("a day shows who was there at each time", () => {
  assert.equal(calls(9), "")
  assert.equal(calls(10), "K1ABC")
  assert.equal(calls(13), "K1ABC K1ABD", "still reported before the one that was")
  assert.equal(calls(26), "K1ABC K1ABD")
  assert.equal(calls(27), "K1ABC", "15 minutes after its last report")
  assert.equal(calls(35), "")
  assert.equal(calls(600, "20M"), "")
  assert.deepEqual(countsAt(day, START + 13 * MIN), [{ band: "20M", here: 1, others: 1 }])
})

test("playing goes over the times when nobody was there, and ends with the day", () => {
  const end = START + 1440 * MIN - 1
  const after = (minute: number, by: number) => (stepped(day, START + minute * MIN, by * MIN, end) - START) / MIN
  assert.equal(nextNews(day, START - 1), START + 10 * MIN)
  assert.equal(after(0, 5), 10)
  assert.equal(after(12, 5), 17)
  assert.equal(after(33, 5), 600)
  assert.equal(stepped(day, START + 620 * MIN, 5 * MIN, end), end)
})

test("days are UTC days, as far back as stations are kept", () => {
  assert.equal(dayName(START), "2026-12-17")
  assert.equal(oldestDay(START), "2026-09-18")
})
