import assert from "node:assert/strict"
import { test } from "node:test"
process.env.TZ = "America/New_York"
import { chaseRange, chosen, drafts, localDay } from "./chaser.ts"

test("a local day becomes UTC times, also when the clocks change", () => {
  assert.equal(localDay("2026-12-22"), Date.UTC(2026, 11, 22, 5))
  assert.equal(localDay("2026-03-08", 1)! - localDay("2026-03-08")!, 23 * 3_600_000)
  assert.equal(localDay("2026-02-30"), null)
  assert.equal(localDay("22.12.2026"), null)
})

test("the next file starts where the last one ended", () => {
  const now = Date.UTC(2026, 11, 22, 20)
  const first = chaseRange("2026-12-20", "2026-12-22", null, now)
  assert.deepEqual(first, { from: Date.UTC(2026, 11, 20, 5), to: now })
  assert.deepEqual(chaseRange("", "", now, now + 5), { from: now, to: now + 5 })
  assert.deepEqual(chaseRange("", "", null, now), { from: 0, to: now })
  assert.equal(typeof chaseRange("2026-12-22", "2026-12-20", null, now), "string")
})

test("a line can be left out or changed without touching the log", () => {
  const row = { row: { id: 7 }, summit: "W1/AA-001", own: "", again: true, note: "tnx" } as never
  const lines = drafts([row, { ...(row as object), row: { id: 8 } } as never])
  lines[0].keep = false
  lines[1].note = "changed"
  assert.deepEqual(chosen(lines), [{ id: 8, summit: "W1/AA-001", own: "", note: "changed" }])
})
