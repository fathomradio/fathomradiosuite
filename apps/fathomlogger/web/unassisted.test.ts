import assert from "node:assert/strict"
import { test } from "node:test"

import type { ContestSetup } from "./api.ts"
import { readUnassisted, turnUnassisted, unassistedLine, UNASSISTED_KEY } from "./unassisted.ts"

test("an unassisted entry stays one through a restart, and every change is kept", () => {
  const data = new Map<string, string>()
  const store = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v) }
  const setup = { id: "CQ-WW-CW", points: 1, multiplier: "none", since: "2026-11-28T00:00" } as ContestSetup
  const first = readUnassisted(store, setup)
  assert.equal(first.on, false)
  assert.match(unassistedLine(first), /not switched on/)
  const at = Date.UTC(2026, 10, 27, 23, 50)
  const on = turnUnassisted(store, first, true, at)
  assert.equal(turnUnassisted(store, on, true, at + 1), on, "nothing changed")
  assert.deepEqual(readUnassisted(store, setup), on)
  const off = turnUnassisted(store, on, false, at + 3_600_000)
  assert.equal(unassistedLine(off), "Unassisted from 2026-11-27 23:50 UTC. Spots shown again from 2026-11-28 00:50 UTC.")
  assert.equal(readUnassisted(store, { ...setup, since: "2027-11-27T00:00" }).on, false, "next year")
  assert.equal(readUnassisted(store, null).on, false)
  data.set(UNASSISTED_KEY, "{broken")
  assert.equal(readUnassisted(store, setup).on, false)
})
