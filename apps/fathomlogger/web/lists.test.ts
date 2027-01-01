import assert from "node:assert/strict"
import { test } from "node:test"

import { daysSince, listNote, memberText, placeHistory, placeText } from "./lists.ts"

const now = Date.UTC(2026, 11, 17, 12)

test("a list says how old it is", () => {
  const l = { kind: "lotw" as const, rows: 0, fetchedMs: 0, fresh: false, busy: false, problem: "" }
  assert.equal(listNote(l, now), "Not fetched")
  assert.equal(listNote({ ...l, kind: "hunted" }, now), "Not read yet")
  assert.equal(listNote({ ...l, rows: 239355, fetchedMs: now }, now), "239,355 entries, from today")
  assert.equal(listNote({ ...l, rows: 5, fetchedMs: now - 3 * 86_400_000 }, now), "5 entries, 3 days old")
  assert.equal(listNote({ ...l, busy: true }, now), "Downloading…")
  assert.equal(daysSince("2026-12-01", now), 16)
})

test("members, parks and summits read in words", () => {
  assert.equal(memberText(undefined), "")
  assert.equal(memberText({ lotw: "2026-12-01", eqsl: true, clublog: null, oqrs: true }), "LoTW, last upload 2026-12-01 · eQSL · takes card requests at Club Log")
  const summit = { reference: "W1/AA-001", name: "Example Peak", area: "Example Hills", grid: "FN31SM", altM: 500, points: 1, bonus: 3, activations: 0, hunted: null, closed: true }
  assert.equal(placeText(summit), "Example Peak · 500 m · 1 point, 3 more in season · Example Hills · never activated · FN31SM · does not count today")
  assert.equal(placeText({ ...summit, altM: null, points: null, bonus: null, activations: null, closed: false }), "Example Peak · Example Hills · FN31SM")
  assert.equal(placeText({ ...summit, altM: null, points: null, bonus: null, activations: null, hunted: 1, closed: false }), "Example Peak · Example Hills · FN31SM · the park site credits you with 1 contact")
  assert.equal(placeHistory([], "2026-12-17"), "never worked")
  assert.equal(placeHistory([{ date: "2026-12-17", call: "K1ABC" }, { date: "2026-12-01", call: "K1ABD" }], "2026-12-17"), "worked 2 times, today with K1ABC")
  assert.equal(placeHistory([{ date: "2026-12-01", call: "K1ABD" }], "2026-12-17"), "worked 1 time, last on 2026-12-01")
})
