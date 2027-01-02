import assert from "node:assert/strict"
import { test } from "node:test"

import type { SpotRow } from "./bus.ts"
import { askedOf, inContest, slotKey } from "./contest-spots.ts"

const spot = (over: Partial<SpotRow>): SpotRow => ({ call: "K1ABC", freqHz: 14_025_000, mhz: "14.025", band: "20M", mode: "CW", sources: ["cluster"], reporter: "", comment: "", heardMs: 0, dupe: false, needs: ["new county, at home"], activations: [], ...over })

test("a contest's own dupes and multipliers take the place of the log's", () => {
  const spots = [spot({}), spot({ call: "K1ABD", dupe: true }), spot({ band: "40M", freqHz: 7_025_000 })]
  const seen = inContest(spots, new Map([
    [slotKey(spots[0]!), { dupe: true, counts: true, needs: [] }],
    [slotKey(spots[1]!), { dupe: false, counts: true, needs: ["new zone"] }],
  ]))
  assert.deepEqual(seen.map((s) => [s.dupe, s.needs]), [[true, []], [false, ["new zone"]], [false, []]])
  assert.equal(spots[0]!.needs.length, 1, "the log's own view comes back after the contest")
  assert.equal(slotKey(spot({ freqHz: 14_025_300 })), slotKey(spot({})))
  assert.deepEqual(askedOf(spot({ homeState: "MA" })), { call: "K1ABC", freqHz: 14_025_000, mode: "CW", state: null, homeState: "MA" })
})
