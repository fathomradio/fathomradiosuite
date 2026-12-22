import assert from "node:assert/strict"
import { test } from "node:test"

import { previewBackend } from "./preview.ts"
import { settledNote, sharedLine, sideTitle } from "./shared.ts"

test("a key that covers nothing does not read as no conflicts", () => {
  assert.match(sharedLine({ shared: 0, conflicts: [] }), /shares no contacts/)
  assert.equal(sharedLine({ shared: 1, conflicts: [] }), "1 contact shared, no conflicts")
})

test("a conflict is settled once, with words that name the side kept", async () => {
  const backend = previewBackend()
  const log = await backend.sharedContacts("preview.key")
  assert.equal(sharedLine(log), "12 contacts shared, 2 conflicts to settle")
  for (const c of log.conflicts) for (const d of c.differences) assert.equal(d.values.length, c.sides.length)
  const [edited, removed] = log.conflicts
  assert.deepEqual(removed.sides.map(sideTitle), ["This log", "Another computer (deleted)"])
  assert.match(settledNote(edited.sides[1]), /^Kept the version of K1ABC from the other computer\. The other computers/)
  assert.match(settledNote(removed.sides[1]), /^Kept W1AMXY deleted\./)
  await assert.rejects(backend.resolveConflict("preview.key", edited.contact, removed.sides[0].version))
  const left = await backend.resolveConflict("preview.key", edited.contact, edited.sides[1].version)
  assert.deepEqual(left.conflicts, [removed])
  await assert.rejects(backend.resolveConflict("preview.key", edited.contact, edited.sides[1].version))
})
