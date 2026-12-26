import assert from "node:assert/strict"
import { test } from "node:test"

import { BandPictures, callsIn, noiseOf, PICTURE_LINES } from "./src/band-pictures.ts"

const line = (levels: number[], lowHz = 7_020_000) => ({ index: 1, lowHz, highHz: lowHz + 20_000, dbMin: -120, dbMax: -20, levels })

test("each band keeps its own lines until it retunes or stops", () => {
  const pictures = new BandPictures()
  for (let n = 0; n < 100; n += 1) pictures.add(line([0, 255]), n)
  const picture = pictures.get(1, 100)!
  assert.equal(picture.lines.length, PICTURE_LINES)
  assert.deepEqual([...picture.lines[0]], [-120, -20])
  assert.equal(pictures.get(2, 100), null)
  pictures.add(line([0, 0], 14_020_000), 200)
  assert.equal(pictures.get(1, 200)!.lines.length, 1)
  assert.equal(pictures.get(1, 60_000), null, "its receiver went away")
  for (const bad of [null, {}, { ...line([1]), highHz: 1 }, { ...line([]) }, { ...line([1]), index: "1" }]) pictures.add(bad, 300)
  assert.equal(pictures.get(1, 200)!.lines.length, 1)
})

test("a strip names the newest call where two would overlap", () => {
  const spot = (callsign: string, rfHz: number, seenAt: number) => ({ callsign, rfHz, seenAt })
  const calls = callsIn({ lowHz: 7_020_000, highHz: 7_040_000 }, [spot("K1AMXT", 7_030_000, 1), spot("W1AMXY", 7_030_200, 2), spot("K1ABC", 14_030_000, 3), spot("N0CALL", 7_025_000, 1)], 0.09)
  assert.deepEqual(calls, [{ call: "W1AMXY", left: 0.51 }, { call: "N0CALL", left: 0.25 }])
  assert.equal(noiseOf([Float32Array.from([-100, -90, -20])]), -90)
})
