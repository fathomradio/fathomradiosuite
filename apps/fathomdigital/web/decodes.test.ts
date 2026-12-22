import assert from "node:assert/strict"
import { test } from "node:test"

import type { Heard } from "./api.ts"
import { EMPTY, hear, isCq, rawHex, rowLine, sent, type Decodes } from "./decodes.ts"

const signal = (id: number, center_hz: number): Heard => ({ type: "signal", id, mode: "psk31", center_hz, width_hz: 62, snr_db: 9.6, reversed: false })
const text = (id: number, value: string, at_ms = 0): Heard => ({ type: "text", id, text: value, at_ms })
const all = (heard: Heard[], from: Decodes = EMPTY) => heard.reduce((s, h) => hear(s, h, 5), from)

test("signals that talk at the same time keep their own lines", () => {
  const s = all([signal(1, 820), signal(2, 1240), text(1, "CQ de "), text(2, "hello"), text(1, "N0CALL\r\n\r\nFN31"), text(2, " there")])
  assert.deepEqual(s.rows.map((r) => [r.signal, r.text]), [[1, "CQ de N0CALL"], [2, "hello there"], [1, "FN31"]])
  assert.equal(rowLine(s.rows[0]!), "00:00:00  820 Hz  10 dB  psk31  CQ de N0CALL")
  assert.equal(new Set(s.rows.map((r) => r.key)).size, 3)
})

test("a long over breaks at a space, and text without spaces anyway", () => {
  const words = all([signal(1, 820), text(1, "N0CALL ".repeat(12))])
  assert.ok(words.rows.length === 2 && words.rows.every((r) => r.text.trim().length <= 72 && !r.text.startsWith(" ")))
  const solid = all([signal(1, 820), text(1, "R".repeat(100))])
  assert.deepEqual(solid.rows.map((r) => r.text.length), [72, 28])
})

test("a signal that is lost is no longer marked, and its text stays", () => {
  const s = all([signal(1, 820), text(1, "73"), { type: "lost", id: 1 }, text(1, "late"), signal(1, 900), text(1, "CQ")])
  assert.deepEqual(s.rows.map((r) => [r.hz, r.text]), [[820, "73"], [900, "CQ"]])
  assert.deepEqual(s.signals.map((x) => x.centerHz), [900])
})

test("a stop is quiet and a fault is shown", () => {
  const on = all([signal(1, 820), text(1, "CQ")])
  assert.equal(all([{ type: "ended", why: null }], on).rows.length, 1)
  const fault = all([{ type: "ended", why: "the device was unplugged" }], on)
  assert.deepEqual([fault.rows[1]!.kind, fault.rows[1]!.text, fault.signals.length], ["note", "the device was unplugged", 0])
  assert.equal(all([{ type: "gap", samples: 480 }, text(1, "DE")], on).rows.length, 3)
})

test("packets show repeats and their bytes, and the list has an end", () => {
  const packet = (duplicate: boolean): Heard => ({ type: "packet", text: "N0CALL>APRS: status", octets: [0x82, 0x0], duplicate, at_ms: 1 })
  const s = all([packet(false), packet(true)])
  assert.deepEqual(s.rows.map((r) => r.kind), ["packet", "repeat"])
  assert.equal(rawHex(s.rows[0]!.octets!), "82 00")
  assert.equal(all(Array.from({ length: 600 }, () => packet(false))).rows.length, 500)
})

test("only a whole word is a CQ", () => {
  assert.ok(isCq("cq de N0CALL") && isCq("RY CQ") && !isCq("ACQUIRE"))
})

test("a sent message is marked, and does not cut a signal that is talking", () => {
  const s = hear(sent(all([signal(1, 820), text(1, "N0")]), 0, 1000, "psk31", "K"), text(1, "CALL"))
  assert.deepEqual(s.rows.map((r) => [r.kind, r.text]), [["text", "N0CALL"], ["sent", "K"]])
  assert.equal(rowLine(s.rows[1]!), "00:00:00  1000 Hz  psk31 sent  K")
})
