import assert from "node:assert/strict"
import { test } from "node:test"

import type { Transfer } from "./api.ts"
import { aboutLine, canSave, stateLine, tone } from "./files.ts"

const t = (over: Partial<Transfer>): Transfer => ({
  number: 1, direction: "send", peer: "K1ABC", broadcast: false, name: "log.adi", size: 4000, done: 1500, state: "moving",
  changed_ms: 0, snr_db: 8.4, retries: 1, signature: null, held: false, saved_to: null, ...over,
})

test("delivered is never called checked", () => {
  assert.match(stateLine(t({ state: "verified" })), /checked by the other station/)
  assert.match(stateLine(t({ state: "unchecked" })), /not checked/)
  assert.match(stateLine(t({ state: "sent" })), /not confirmed/)
  assert.deepEqual([tone(t({ state: "verified" })), tone(t({ state: "unchecked" })), tone(t({ state: "damaged" }))], ["good", "plain", "bad"])
})

test("a line tells who, how much and how well", () => {
  assert.equal(aboutLine(t({})), "To K1ABC · 1.5 kB of 4.0 kB · 8 dB · 1 repeat")
  assert.equal(aboutLine(t({ peer: "*", state: "sent", snr_db: null, retries: 0 })), "To everyone · 4.0 kB")
  assert.equal(stateLine(t({ state: "stopped", why: "no answer", can_resume: true })), "Stopped: no answer. You can resume it")
})

test("only a received file that has ended can be saved", () => {
  assert.ok(canSave(t({ direction: "receive", held: true, state: "verified" })))
  assert.ok(!canSave(t({ direction: "receive", held: true })) && !canSave(t({ state: "verified" })))
  assert.ok(!canSave(t({ direction: "receive", held: true, state: "stopped" })))
})
