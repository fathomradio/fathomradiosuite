import assert from "node:assert/strict"
import { test } from "node:test"

import type { TallyRow } from "./api.ts"
import { propagationChoices } from "./contacts.ts"
import { previewBackend } from "./preview.ts"
import { best, reachText } from "./scorecard.ts"
import { partialNote, SLOT_AWARDS, sourceNote } from "./slots.ts"

test("the best line has the most contacts and the first wins a tie", () => {
  const row = (name: string, contacts: number): TallyRow => ({ name, contacts, confirmed: 0, stations: 1, farthest: null, nearest: null, measured: 0 })
  assert.equal(best([row("40M", 2), row("20M", 5), row("15M", 5)])?.name, "20M")
  assert.equal(best([]), null)
  assert.equal(reachText({ contact: 1, call: "K1ABC", km: 1234 }), "K1ABC, 1,234 km")
  assert.equal(reachText({ contact: 1, call: "K1ABC", km: 1609.344 }, "imperial"), "K1ABC, 1,000 mi")
  assert.equal(reachText({ contact: 1, call: "K1ABC", km: 0 }), "K1ABC, same grid")
})

test("a propagation mode ADIF does not have stays a choice", () => {
  assert.deepEqual(propagationChoices("ODD")[0], ["ODD", "ODD, as recorded"])
  assert.equal(propagationChoices("ES").filter(([code]) => code === "ES").length, 1)
  assert.equal(propagationChoices("")[0][0], "AS")
})

test("every award list says where it comes from", () => {
  for (const [award] of SLOT_AWARDS) assert.ok(sourceNote(award) && partialNote(award))
})

test("the preview scorecard adds up", async () => {
  const card = await previewBackend(() => new Date("2026-12-20T19:51:00Z")).scorecard([])
  assert.equal(card.bands.reduce((n, r) => n + r.contacts, 0), card.total.contacts)
  assert.equal(card.modes.reduce((n, r) => n + r.contacts, 0), card.total.contacts)
})
