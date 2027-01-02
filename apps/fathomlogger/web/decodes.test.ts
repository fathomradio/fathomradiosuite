import assert from "node:assert/strict"
import { test } from "node:test"

import type { Decode, Decoder } from "./bus.ts"
import { ageText, doing, dtText, exchangeOf, hear, reportIn, reportsTo, sessionTotals, turnOf } from "./decodes.ts"

const T = Date.UTC(2026, 11, 17, 12)
const decode = (over: Partial<Decode> = {}): Decode => ({
  id: "1", utcMs: T, program: "one", message: "CQ K1ABC FN31", mode: "FT8", freqHz: 14_075_200, band: "20M", audioHz: 1200, snr: -10, dtMs: 100,
  call: "K1ABC", to: "", grid: "FN31", powerDbm: null, doubtful: false, playback: false, ...over,
})
const decoder = (over: Partial<Decoder> = {}): Decoder => ({ program: "one", dialHz: 14_074_000, mode: "FT8", myCall: "N0CALL", dxCall: "", txEnabled: false, transmitting: false, txMessage: "", periodS: 0, ...over })

test("a decode says its turn, its age and its time error", () => {
  assert.equal(turnOf(decode()), "even")
  assert.equal(turnOf(decode({ utcMs: T + 15_000 })), "odd")
  // FT4 periods start on half seconds, which a decoder rounds to a whole one.
  assert.equal(turnOf(decode({ mode: "FT4", utcMs: T + 7_000 })), "odd")
  assert.equal(turnOf(decode({ mode: "Q65" })), null)
  assert.equal(turnOf(decode({ mode: "Q65", utcMs: T + 30_000 }), 30), "odd")
  assert.deepEqual([ageText(T, T + 9_900), ageText(T, T + 250_000), ageText(T, T + 3_700_000), ageText(T + 5, T)], ["9 s", "4 min", "1 h 1 min", "0 s"])
  assert.deepEqual([dtText(250), dtText(-1000), dtText(0)], ["+0.3", "−1.0", "0.0"])
})

test("the exchange comes from the decoder and from who is called", () => {
  const s = { call: "K1ABC", decode: decode({ to: "N0CALL/P", message: "N0CALL/P K1ABC -12" }) }
  assert.equal(exchangeOf(s, [decoder()], ""), "calling you")
  assert.equal(exchangeOf(s, [], "N0CALL"), "calling you")
  assert.equal(exchangeOf(s, [], "K1ABD"), null)
  assert.equal(exchangeOf(s, [decoder({ dxCall: "K1ABC" })], ""), "working")
  assert.deepEqual([reportIn("N0CALL K1ABC R-12"), reportIn("N0CALL K1ABC +03"), reportIn("N0CALL K1ABC RR73"), reportIn("CQ K1ABC FN31")], ["-12", "+03", null, null])
  assert.deepEqual({ ...reportsTo(["N0CALL"], [s.decode, decode({ to: "K1ABD", message: "K1ABD K1ABC -01" })]) }, { K1ABC: { db: "-12", atMs: T } })
  assert.equal(doing(decoder({ transmitting: true, txMessage: "K1ABC N0CALL FN31" })), "Transmitting: K1ABC N0CALL FN31")
  assert.equal(doing(decoder({ dxCall: "K1ABC", txEnabled: true })), "Set to call K1ABC, sends in its turn")
  assert.equal(doing(decoder()), "Receiving")
})

test("the session counts each station and each message once", () => {
  let s = hear(new Map(), [decode(), decode({ id: "2", band: "40M", grid: "FN32", snr: -3, utcMs: T + 1 }), decode({ id: "3", call: "" }), decode({ id: "4", playback: true })])
  s = hear(s, [decode({ id: "2" }), decode({ id: "5", call: "K1ABD", grid: "" })])
  const [one] = [...s.values()]
  assert.equal(s.size, 2)
  assert.deepEqual([one.count, one.bestDb, one.grids, one.bands, one.last.map((d) => d.id)], [2, -3, ["FN31", "FN32"], ["20M", "40M"], ["2", "1"]])
  assert.equal(sessionTotals([...s.values()], () => ({ entity: "Example", zone: 5 })), "2 stations, 1 entity, 2 grids, 1 CQ zone on 20M 40M")
  assert.equal(sessionTotals([], () => undefined), "No stations")
})
