import assert from "node:assert/strict"
import { test } from "node:test"

import { EMPTY, hear, type Decodes } from "./decodes.ts"
import { formsIn } from "./forms.ts"

const FORM = `ICS 213 GENERAL MESSAGE
TO: SHELTER MANAGER
FROM: NET CONTROL
SUBJECT: COTS
DATE: 2026-10-03
TIME: 1805Z
MESSAGE:
SEND 20 COTS AND 40 BLANKETS TO THE SCHOOL ON THE HILL BEFORE THE ROAD IS CLOSED TONIGHT.
CALL BACK WHEN THEY ARE THERE.
END MESSAGE
WORDS: 24
APPROVED BY: N0CALL`

const signal = (state: Decodes, id: number) => hear(state, { type: "signal", id, mode: "psk31", center_hz: 1000 + 100 * id, width_hz: 31, snr_db: 12, reversed: false })
const text = (state: Decodes, id: number, words: string, at_ms: number) => [...words].reduce((s, ch, n) => hear(s, { type: "text", id, text: ch, at_ms: at_ms + n }), state)

test("a form is put together as it was sent, beside another signal", () => {
  let state = signal(signal(EMPTY, 1), 2)
  const parts = `DE N0CALL\r\n${FORM.replaceAll("\n", "\r\n")}\r\nK\r\n`.match(/[^]{1,7}/g)!
  parts.forEach((part, n) => {
    state = text(state, 1, part, 1_000 + 10 * n)
    state = text(state, 2, "CQ CQ DE K1ABC ", 1_005 + 10 * n)
  })
  assert.ok(state.rows.some((r) => r.broken === " "), "the long line was not broken")
  const [form, ...more] = formsIn(state.rows)
  assert.equal(more.length, 0)
  assert.equal(form!.text, `${FORM}\nK`)
  assert.deepEqual([form!.hz, form!.whole], [1100, true])
})

test("a word that is longer than a line stays one word", () => {
  const long = "X".repeat(100)
  const state = text(signal(EMPTY, 1), 1, `ICS 213 GENERAL MESSAGE\nMESSAGE:\n${long} Y\n`, 0)
  assert.equal(formsIn(state.rows)[0]!.text, `ICS 213 GENERAL MESSAGE\nMESSAGE:\n${long} Y`)
})

test("each form is found, the newest first, and a cut off one says so", () => {
  let state = text(signal(EMPTY, 1), 1, `${FORM}\nICS 213 General Message\nTO: K1ABC\n`, 0)
  assert.deepEqual(formsIn(state.rows).map((f) => f.whole), [false, true])
  state = hear(state, { type: "lost", id: 1 })
  assert.equal(formsIn(state.rows).length, 2)
  assert.deepEqual(formsIn(text(signal(EMPTY, 1), 1, "I SENT AN ICS 213 GENERAL MESSAGE\n", 0).rows), [])
})
