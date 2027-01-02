import assert from "node:assert/strict"
import { test } from "node:test"

import type { BandChance, ChancesView } from "./api.ts"
import { basisText, cellText, percent, toTry, whyBand } from "./chances.ts"

const hours = (hour: number, worked: number, active: number) => Array.from({ length: 24 }, (_, h) => (h === hour ? { worked, active } : { worked: 0, active: 0 }))
const band = (name: string, more: Partial<BandChance> = {}): BandChance => ({ band: name, hours: hours(12, 0, 0), sure: 0, heardMe: 0, heardMeMin: null, heardHere: 0, heardHereMin: null, ...more })

test("a band says why, with its days", () => {
  assert.deepEqual(whyBand(band("20m", { hours: hours(12, 6, 10) }), 12), ["Worked on 6 of the 10 days you were on 20m around this hour"])
  assert.deepEqual(whyBand(band("10m", { heardMe: 1, heardMeMin: 20, heardHere: 2, heardHereMin: 130 }), 12), [
    "1 station there reported hearing you, the last 20 min ago", "Your receivers heard 2 stations there, the last 2 h ago", "You were never on 10m around this hour",
  ])
  assert.match(whyBand(band("40m", { hours: hours(12, 0, 1) }), 12)[0]!, /Never worked on the 1 day /)
})

test("only a band with a reason is worth a try now", () => {
  const view = { hour: 12, bands: [band("10m", { heardMeMin: 20 }), band("15m", { heardHereMin: 61 }), band("20m", { hours: hours(12, 1, 9) }), band("40m", { hours: hours(3, 5, 9) })] } as ChancesView
  assert.deepEqual(toTry(view).map((b) => b.band), ["10m", "20m"])
})

test("counts are told as they are", () => {
  assert.equal(percent({ worked: 1, active: 3 }), 33)
  assert.equal(percent({ worked: 0, active: 0 }), null)
  assert.equal(percent(undefined), null)
  assert.equal(cellText("20m", 7, { worked: 0, active: 0 }), "20m, 07 UTC: never on the band")
  assert.equal(basisText({ counted: 9, there: 2, place: "Japan", away: 1, unplaced: 0 } as ChancesView), "9 contacts counted, 2 of them with Japan. 1 left out because they were made far from your grid.")
})
