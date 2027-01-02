import assert from "node:assert/strict"
import { test } from "node:test"

import { activationNote, bothActive, draftRef, parkSpotFor, programOf, shows, type Activation, planTime, plannedNow } from "./activations.ts"
import { nextLine, spotDraft } from "./entry.ts"

const park = (reference: string | null, status: Activation["status"] = "new"): Activation => ({ program: "POTA", reference, name: null, status })
const summit: Activation = { program: "SOTA", reference: "W1/XX-001", name: null, status: "today" }
const area = (reference: string): Activation => ({ program: "WWFF", reference, name: null, status: "new" })

test("a reference says which program it is of", () => {
  assert.deepEqual(["US-9998", "W1/XX-001", "KFF-9998", "9aff-9998,9AFF-9999", "FF-9998"].map(programOf), ["POTA", "SOTA", "WWFF", "WWFF", "POTA"])
})

test("a draft takes the parks, or the summit when there is no park", () => {
  assert.equal(draftRef([park("US-9998"), park("US-9999"), summit]), "US-9998,US-9999")
  assert.equal(draftRef([park(null), summit]), "W1/XX-001")
  assert.equal(draftRef([park(null)]), "")
  assert.equal(draftRef([area("KFF-9998"), area("KFF-9999")]), "KFF-9998,KFF-9999")
  assert.equal(draftRef([area("KFF-9998"), park("US-9998")]), "US-9998")
  const line = nextLine({ freqHz: 7_030_000, mode: "CW", myRef: "US-9997" })
  const draft = spotDraft(line, { call: "K1ABC", freqHz: 14_060_000, mode: "CW", activations: [park("US-9998")] })
  assert.deepEqual([draft?.theirRef, draft?.myRef, draft?.comment], ["US-9998", "US-9997", ""])
})

test("park to park needs both stations at parks", () => {
  assert.equal(bothActive([park("US-9998")], "US-9997"), "park to park")
  assert.equal(bothActive([park(null)], "US-9997"), "park to park")
  assert.equal(bothActive([summit], "W1/XX-002"), "summit to summit")
  assert.equal(bothActive([summit], "US-9997"), null)
  assert.equal(bothActive([area("KFF-9998")], "KFF-9999"), "WWFF to WWFF")
  assert.equal(bothActive([park("US-9998")], "KFF-9999"), null)
  assert.equal(bothActive([park("US-9998")], " "), null)
})

test("the note and the filter follow the log", () => {
  assert.equal(activationNote(park("US-9998")), "")
  assert.equal(activationNote(park(null, "unknown")), "no reference given")
  assert.equal(activationNote(summit), "worked today")
  const plain = { needs: [], watched: [], activations: [] }
  assert.deepEqual([shows("all", plain), shows("needed", plain), shows("activations", plain)], [true, false, false])
  assert.equal(shows("needed", { ...plain, needs: ["new grid"] }), true)
  assert.equal(shows("needed", { ...plain, watched: ["Friend"] }), true)
  assert.equal(shows("activations", { ...plain, activations: [summit] }), true)
})

test("a park just worked can be offered as a spot", () => {
  const now = Date.UTC(2026, 11, 17, 19, 44)
  const of = (theirRef: string, hz = 14_025_000) => parkSpotFor({ call: "K1ABC", theirRef, mode: "CW" }, hz, now)
  assert.deepEqual(of("US-9998,US-9999"), { call: "K1ABC", hz: 14_025_000, reference: "US-9998", note: "CW POTA US-9998", key: "K1ABC US-9998 14 2026-12-17", untilMs: now + 600_000 })
  assert.equal(of("KFF-9998")?.note, "CW WWFF KFF-9998")
  assert.equal(of(""), null)
  assert.equal(of("W1/AA-001"), null)
  assert.notEqual(of("US-9998")!.key, of("US-9998", 7_030_000)!.key)
})

test("a plan tells when, and counts only while it lasts", () => {
  const now = Date.UTC(2026, 11, 23, 15)
  const plan = (from: number, to: number) => ({ call: "K1ABC", reference: "US-9998", name: "", area: "", startMs: now + from * 3_600_000, endMs: now + to * 3_600_000, frequencies: "", comment: "" })
  assert.equal(planTime(plan(-1, 3), now), "now until 18:00")
  assert.equal(planTime(plan(-1, 24), now), "now until 2026-12-24 15:00")
  assert.equal(planTime(plan(3, 6), now), "today 18:00 to 21:00")
  assert.equal(planTime(plan(23, 26), now), "2026-12-24 14:00 to 17:00")
  assert.equal(plannedNow([plan(-1, 3), plan(3, 6)], "K1ABC", now).length, 1)
  assert.equal(plannedNow([plan(-1, 3)], "K1ABD", now).length, 0)
})
