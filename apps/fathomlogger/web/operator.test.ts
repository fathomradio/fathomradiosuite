import assert from "node:assert/strict"
import { test } from "node:test"
import { nextLine } from "./entry.ts"
import { addParked, park, parkedLabel, readParked, saveParked, type ParkedDraft, seatLabel, shiftTimes } from "./operator.ts"

const line = { ...nextLine({ freqHz: 14_025_000, mode: "CW", myRef: "" }), call: "K1AMXT", comment: "half done" }

test("a parked draft keeps the operator who started it", () => {
  const first = park(line, "K1ABC", "a", 1)
  assert.equal(first.line.operator, "K1ABC")
  // Opened again by someone else and parked again, it still belongs to K1ABC.
  assert.equal(park(first.line, "W1AMXY", "b", 2).line.operator, "K1ABC")
  // Nobody named is not the same as whoever sits there next.
  const nobody = park(line, null, "c", 3)
  assert.equal(park(nobody.line, "W1AMXY", "d", 4).line.operator, "")
  assert.equal(parkedLabel(first), "K1AMXT on 14.025 CW, by K1ABC")
  assert.equal(parkedLabel(nobody), "K1AMXT on 14.025 CW, by the station call")
})

test("a new line never carries the old operator", () => {
  assert.equal("operator" in nextLine(park(line, "K1ABC", "a", 1).line), false)
})

test("parked drafts survive a restart and a full list refuses more", () => {
  const kept = new Map<string, string>()
  const storage = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) }
  assert.deepEqual(readParked(storage), [])
  let parked: ParkedDraft[] = []
  for (let n = 0; n < 20; n++) parked = addParked(parked, park(line, "K1ABC", String(n), n))!
  assert.equal(addParked(parked, park(line, "K1ABC", "more", 0)), null)
  saveParked(storage, parked)
  assert.deepEqual(readParked(storage), parked)
  for (const bad of ["{", "3", '[1,null,{"id":"x"}]']) {
    storage.setItem("fathomlogger.parked", bad)
    assert.deepEqual(readParked(storage), [])
  }
})

test("the seat says who sits, where and who types", () => {
  assert.equal(seatLabel("K1ABC", { position: null, helper: null }), "K1ABC")
  assert.equal(seatLabel("K1ABC", { position: "R01", helper: "K1ABD" }), "K1ABC at R01, typed by K1ABD")
  const now = Date.UTC(2026, 11, 17, 20, 30)
  assert.equal(shiftTimes(Date.UTC(2026, 11, 17, 19, 44), null, now), "since 1944 UTC")
  assert.equal(shiftTimes(Date.UTC(2026, 11, 16, 23, 5), Date.UTC(2026, 11, 17, 0, 10), now), "2026-12-16 2305 to 0010 UTC")
})
