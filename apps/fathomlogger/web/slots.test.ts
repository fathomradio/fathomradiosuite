import assert from "node:assert/strict"
import test from "node:test"
import { slotStatus, slotsShown } from "./slots.ts"

test("each list shows its own part of an award", () => {
  const slot = (key: string, worked: boolean, confirmed: boolean, granted = false) => ({ name: key, key, worked, confirmed, granted, cells: [] })
  const slots = [slot("CT", true, true), slot("MA", true, false), slot("NY", false, false), slot("RI", true, false, true)]
  const keys = (filter: Parameters<typeof slotsShown>[1]) => slotsShown(slots, filter).map((s) => s.key)
  assert.deepEqual(keys("needed"), ["NY"])
  assert.deepEqual(keys("unconfirmed"), ["MA"])
  assert.deepEqual(keys("all"), ["CT", "MA", "NY", "RI"])
  assert.deepEqual(slots.map(slotStatus), ["Confirmed", "Worked", "Needed", "Granted"])
})
