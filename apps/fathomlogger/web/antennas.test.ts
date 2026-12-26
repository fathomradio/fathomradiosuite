import assert from "node:assert/strict"
import test from "node:test"

import { signed, theTwo, verdict } from "./antennas.ts"
import type { Compared } from "./api.ts"

const row = (over: Partial<Compared> = {}): Compared => ({ band: "20M", continent: null, stations: 12, pairs: 30, median: 4, low: 1, high: 6.5, ...over })

test("a comparison says who is stronger only when the stations agree", () => {
  assert.equal(verdict(row(), "Beam", "Wire"), "Beam is stronger by about 4 dB")
  assert.equal(verdict(row({ median: -2.5, low: -4, high: -1 }), "Beam", "Wire"), "Wire is stronger by about 2.5 dB")
  assert.equal(verdict(row({ low: -1 }), "Beam", "Wire"), "No clear difference")
  assert.equal(verdict(row({ stations: 4 }), "Beam", "Wire"), "Too few stations to tell: 4 of at least 5")
  assert.deepEqual([signed(3), signed(-3.5), signed(0)], ["+3 dB", "−3.5 dB", "0 dB"])
})

test("the two last used are compared until others are chosen", () => {
  const known: [string, number][] = [["Wire", 3], ["Beam", 9], ["Loop", 1]]
  assert.deepEqual(theTwo(known, "", ""), ["Wire", "Beam"])
  assert.deepEqual(theTwo(known, "Loop", ""), ["Loop", "Wire"])
  assert.deepEqual(theTwo(known, "", "Wire"), ["Beam", "Wire"])
  assert.deepEqual(theTwo(known, "Loop", "Loop"), ["Loop", "Wire"])
  assert.deepEqual(theTwo([["Wire", 0]], "", ""), ["Wire", ""])
})
