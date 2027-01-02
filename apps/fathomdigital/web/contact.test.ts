import assert from "node:assert/strict"
import { test } from "node:test"

import { adifMode, barred, contactWith, exchanged, exchangeFor, names, wordOf } from "./contact.ts"
import type { Row } from "./decodes.ts"

const NOW = 1_767_225_600_000
const row = (text: string, kind: Row["kind"], ago: number, over: Partial<Row> = {}): Row => ({ key: ago, signal: null, atMs: NOW - ago * 1000, hz: 1000, snrDb: -7, mode: "ft8", text, kind, open: false, ...over })

test("the exchange comes from the messages between the two stations", () => {
  const rows = [
    row("CQ FD K1ABC FN42", "text", 75),
    row("K1ABC N0CALL 1D CT", "sent", 60),
    row("N0CALL K1ABC R 2A EMA", "text", 45),
    row("K1ABD K1ABC 3A CT", "text", 40),
    row("K1ABC N0CALL RR73", "sent", 30),
  ]
  assert.deepEqual(exchanged(rows, "n0call", " k1abc", true, NOW), { atMs: NOW - 30_000, grid: "", sent: "1D CT", rcvd: "2A EMA", note: "" })
  const nobody = exchanged(rows, "N0CALL", "W9XYZ", true, NOW)
  assert.deepEqual([nobody.atMs, nobody.rcvd], [null, ""], "nothing is made up")
  assert.equal(exchanged(rows, "", "K1ABC", true, NOW).rcvd, "")
})

test("a roundup's strength is left out, and a grid is an exchange only in a contest", () => {
  const roundup = [row("<K1ABC> N0CALL 559 CT", "sent", 60), row("TU; N0CALL K1ABC R 579 0012", "text", 45)]
  const got = exchanged(roundup, "N0CALL", "K1ABC", true, NOW)
  assert.deepEqual([got.sent, got.rcvd], ["CT", "0012"])
  const usual = [row("N0CALL K1ABC FN42", "text", 60), row("K1ABC N0CALL -07", "sent", 45), row("N0CALL K1ABC R-12", "text", 30), row("K1ABC N0CALL RR73", "sent", 15)]
  assert.deepEqual(exchanged(usual, "N0CALL", "K1ABC", false, NOW), { atMs: NOW - 15_000, grid: "FN42", sent: "", rcvd: "", note: "Report sent -07, received -12" })
  assert.equal(exchanged(usual, "N0CALL", "K1ABC", true, NOW).rcvd, "FN42")
})

test("JS8 names the sender first", () => {
  const mode = "js8-normal"
  const rows = [row("K1ABC: @ALLCALL CQ CQ CQ FN42", "text", 60, { mode }), row("N0CALL FN31: K1ABC SNR -07", "sent", 45, { mode }), row("K1ABC: N0CALL SNR -12", "text", 15, { mode })]
  assert.deepEqual(exchanged(rows, "N0CALL", "K1ABC", false, NOW), { atMs: NOW - 15_000, grid: "", sent: "", rcvd: "", note: "Report sent -07, received -12" })
})

test("old messages and recordings are no part of a contact", () => {
  const rows = [row("N0CALL K1ABC 2A EMA", "text", 700), row("N0CALL K1ABC 3A CT", "text", 20, { played: true })]
  assert.equal(exchanged(rows, "N0CALL", "K1ABC", true, NOW).rcvd, "")
})

test("modes go by ADIF's names, and Winter Field Day bars two", () => {
  assert.deepEqual(["ft8", "ft4", "js8-turbo", "rtty-45", "qpsk31", "olivia-8-250", "contestia-8-250", "mt63-500-short", "jt65-b", "jt9-h", "hell"].map(adifMode), ["FT8", "FT4", "JS8", "RTTY", "QPSK31", "OLIVIA", "CONTESTI", "MT63", "JT65", "JT9", null])
  assert.ok(barred("WFD", "ft8"))
  assert.equal(barred("WFD", "rtty-45"), null)
  assert.equal(barred("ARRL-FIELD-DAY", "ft8"), null)
})

test("a station is named only by its whole call", () => {
  assert.ok(names("CQ N0CALL FN31", "N0CALL") && names("<n0call> de", "N0CALL"))
  assert.ok(!names("CQ N0CALL/P FN31", "N0CALL") && !names("CQ", ""))
})

test("the exchange follows the logger, and a repeat has the same number", () => {
  assert.equal(exchangeFor("K1ABC", null, "", " 001 ct "), "001 CT")
  assert.equal(exchangeFor("K1ABC", null, "012", "001"), "012")
  const sent = { call: "K1ABC", exchange: "012" }
  // The logger went on to 013 with another station.
  assert.equal(exchangeFor("K1ABC", sent, "013", "001"), "012")
  assert.equal(exchangeFor("W1XYZ", sent, "013", "001"), "013")
  assert.equal(exchangeFor("", sent, "013", "001"), "013")
  assert.equal(exchangeFor("K1ABC", sent, "", "001"), "001")
})

test("words of typed text are calls, exchanges or neither", () => {
  for (const word of ["K1ABC", "k1abc,", "N0CALL", "PJ4/K1ABC", "K1ABC/P"]) assert.ok("call" in (wordOf(word) ?? {}), word)
  assert.deepEqual(wordOf("K1ABC,"), { call: "K1ABC" })
  for (const [word, exchange] of [["047", "047"], ["599047", "047"], ["5NN047", "047"], ["599-047", "047"], ["CT", "CT"], ["FN31", "FN31"], ["FN31PR", "FN31PR"]]) assert.deepEqual(wordOf(word!), { exchange }, word)
  for (const word of ["599", "CQ", "TEST", "DE", "...", ""]) assert.equal(wordOf(word), null, word)
})

test("a finished contact of European VHF has its number without the report", () => {
  const row = (kind: "text" | "sent", text: string, atMs: number) => ({ key: atMs, signal: null, atMs, hz: 1000, snrDb: 0, mode: "ft8", text, kind, open: false })
  const rows = [row("text", "<K1ABC> <K1ABD> 570012 FN42AA", 1_000), row("sent", "<K1ABD> <K1ABC> R 590007 FN31PR", 2_000), row("text", "K1ABC K1ABD RR73", 3_000)]
  const contact = contactWith(rows, "K1ABC", "K1ABD", "ft8", 144_174_000, true, 4_000)
  assert.deepEqual([contact?.exchangeSent, contact?.exchangeRcvd, contact?.utcMs, contact?.mode], ["007 FN31PR", "012 FN42AA", 3_000, "FT8"])
  assert.equal(contactWith(rows, "K1ABC", "K1ABD", "ft8", null, true, 4_000), null)
})
