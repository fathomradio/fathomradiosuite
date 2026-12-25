import assert from "node:assert/strict"
import { test } from "node:test"

import type { Analysis } from "./src/types.ts"
import { sameContest, unassistedWords, withoutCopy } from "./src/unassisted.ts"

test("an unassisted entry keeps the waterfall and drops what was read", () => {
  const spectrogram = { bins: 4 }
  const heard = { spectrogram, spots: [{ callsign: "K1AMXT" }], channels: [{ id: 1, text: "CQ K1AMXT" }] } as unknown as Analysis
  const shown = withoutCopy(heard)!
  assert.deepEqual([shown.spots, shown.channels], [[], []])
  assert.equal(shown.spectrogram, heard.spectrogram)
  assert.equal(heard.spots.length, 1, "it comes back when the switch goes off")
  assert.equal(withoutCopy(shown), shown, "nothing new to draw")
  assert.equal(withoutCopy(null), null)
})

test("the banner says who can end it", () => {
  const view = { contest: "CQ-WW-CW", unassisted: true, silent: false }
  assert.match(unassistedWords(view), /in CQ-WW-CW.*Switch it off in FathomLogger/)
  assert.match(unassistedWords({ ...view, silent: true }), /stay hidden until you say otherwise/)
  assert.ok(sameContest(view, { ...view }) && !sameContest(view, null))
})
