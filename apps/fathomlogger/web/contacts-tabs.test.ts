import assert from "node:assert/strict"
import { test } from "node:test"

import type { ContactEdit } from "./api.ts"
import { CONTACT_TABS, tabOf, withProfile } from "./contacts.ts"

test("each field is on one tab, and a refusal finds it", () => {
  const names = CONTACT_TABS.flatMap((t) => t.fields.map(([name]) => name))
  assert.equal(new Set(names).size, names.length)
  assert.equal(names.length, 38)
  assert.deepEqual([tabOf("call"), tabOf("cqZone"), tabOf("myRig"), tabOf("unknown")], [0, 1, 2, 0])
})

test("the profile fills only what is empty", () => {
  const blank = Object.fromEntries(CONTACT_TABS.flatMap((t) => t.fields.map(([name]) => [name, ""]))) as unknown as ContactEdit
  const profile = { call: "N0CALL", operator: "", grid: "FN31", power: "5", antenna: "Wire", rig: "Radio", place: { kind: "parks" as const, refs: "US-9998" } }
  const filled = withProfile({ ...blank, myGrid: "FN32" }, profile)
  assert.deepEqual([filled.stationCall, filled.myGrid, filled.power, filled.myRef, filled.call], ["N0CALL", "FN32", "5", "US-9998", ""])
})
