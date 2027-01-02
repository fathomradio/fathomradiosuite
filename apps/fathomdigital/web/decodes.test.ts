import assert from "node:assert/strict"
import { test } from "node:test"

import type { Heard } from "./api.ts"
import { clockOff, EMPTY, hear, howText, isCq, rawHex, frameAbout, rowLine, sent, slotsAt, slotsText, withoutOld, type Decodes } from "./decodes.ts"

const signal = (id: number, center_hz: number): Heard => ({ type: "signal", id, mode: "psk31", center_hz, width_hz: 62, snr_db: 9.6, reversed: false })
const text = (id: number, value: string, at_ms = 0): Heard => ({ type: "text", id, text: value, at_ms })
const all = (heard: Heard[], from: Decodes = EMPTY) => heard.reduce((s, h) => hear(s, h, 5), from)

const HOW = { quality: 0.5, early: false, subtracted: false, guessed: false, focused: false, assumed: false, combined: false }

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

test("an announced mode is offered, and one that is not read here is only named", () => {
  const s = all([{ type: "announced", name: "Olivia 8/250", mode: "olivia-8-250", center_hz: 1499.4, reversed: true, at_ms: 77 }, { type: "announced", name: "PAX", mode: null, center_hz: 900, reversed: false, at_ms: 78 }])
  assert.deepEqual(s.rows.map((r) => [r.text, r.offer]), [["Olivia 8/250, reversed", { mode: "olivia-8-250", centerHz: 1499, reverse: true, sinceMs: 77 }], ["PAX, which cannot be decoded here", null]])
  assert.equal(rowLine(s.rows[1]!), "00:00:00  900 Hz  RSID  PAX, which cannot be decoded here")
})

test("a stop is quiet and a fault is shown", () => {
  const on = all([signal(1, 820), text(1, "CQ")])
  assert.equal(all([{ type: "ended", why: null }], on).rows.length, 1)
  const fault = all([{ type: "ended", why: "the device was unplugged" }], on)
  assert.deepEqual([fault.rows[1]!.kind, fault.rows[1]!.text, fault.signals.length], ["note", "the device was unplugged", 0])
  const away = all([{ type: "away", why: "the device was unplugged" }, { type: "started", source: "USB", rate_hz: 48000 }], on)
  assert.ok(away.rows.length === 2 && away.rows[1]!.text.includes("waits for it") && !away.signals.length)
  assert.equal(all([{ type: "gap", samples: 480 }, text(1, "DE")], on).rows.length, 3)
})

test("packets show repeats and their bytes, and the list has an end", () => {
  const packet = (duplicate: boolean): Heard => ({ type: "packet", text: "N0CALL>APRS: status", octets: [0x82, 0x0], duplicate, at_ms: 1 })
  const s = all([packet(false), packet(true)])
  assert.deepEqual(s.rows.map((r) => r.kind), ["packet", "repeat"])
  assert.equal(rawHex(s.rows[0]!.octets!), "82 00")
  assert.equal(frameAbout(s.rows[0]!), "1970-01-01 00:00:00 UTC, 2 bytes")
  assert.match(all([{ type: "no_packets", baud: 9600, at_ms: 1 }]).rows[0]!.text, /9600 baud.*telemetry/)
  const known = hear(EMPTY, { type: "packet", text: "", octets: [1], duplicate: false, at_ms: 1_775_304_000_000, read: "FSK 9600", from: "N0CALL-1" })
  assert.equal(frameAbout(known.rows[0]!), "2026-04-04 12:00:00 UTC, FSK 9600, 1 byte, while N0CALL-1 was followed")
  const played = hear(EMPTY, { type: "packet", text: "", octets: [1, 2], duplicate: false, at_ms: 1, read: "Packet 1200", played: true })
  assert.equal(frameAbout(played.rows[0]!), "From a recording, Packet 1200, 2 bytes")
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

test("each period adds its messages, and only the last one is marked", () => {
  const period = (start_ms: number, dt: number[], left_out = false): Heard => ({
    type: "period", mode: "ft8", start_ms, width_hz: 50, left_out, early: false,
    messages: dt.map((dt_s, n) => ({ ...HOW, id: start_ms + n, text: `CQ K1ABC FN3${n}`, snr_db: -12.4, dt_s, freq_hz: 1500 })),
  })
  const s = all([period(0, [0.1, 0.2]), period(15000, [1.1, -0.2, 1.3])])
  assert.equal(s.rows.length, 5)
  assert.deepEqual(s.signals.map((x) => [x.id, x.centerHz]), [[15000, 1525], [15001, 1525], [15002, 1525]])
  assert.equal(rowLine(s.rows[0]!), "00:00:00  1500 Hz  -12 dB  0.1 s  ft8  CQ K1ABC FN30")
  assert.deepEqual([s.period!.count, clockOff(s.period)], [3, 1.1])
  // Too few to judge the clock, and a quiet period clears the marks.
  assert.equal(clockOff(all([period(0, [2])]).period), null)
  const quiet = all([period(30000, [])], s)
  assert.deepEqual([quiet.rows.length, quiet.signals.length, quiet.period!.count], [5, 0, 0])
  assert.equal(all([period(45000, [], true)], s).rows.at(-1)!.kind, "note")
})

test("a NAVTEX message grows in place and a new receiver does not reach into an old one", () => {
  const navtex = (message: number, state: "receiving" | "complete", text: string, started_ms = 0, repeat = false): Heard => ({ type: "navtex", message, title: `XA07 | ${state}`, text, state, repeat, started_ms })
  const s = all([navtex(1, "receiving", "BUOY 4"), navtex(1, "complete", "BUOY 4\nUNLIT"), navtex(2, "complete", "BUOY 4\nUNLIT", 60000, true), navtex(1, "receiving", "GALE", 90000)])
  assert.deepEqual(s.rows.map((r) => [r.kind, r.open, r.text]), [["text", false, "BUOY 4\nUNLIT"], ["repeat", false, "BUOY 4\nUNLIT"], ["text", true, "GALE"]])
  assert.equal(rowLine(s.rows[0]!), "00:00:00  navtex  XA07 | complete\nBUOY 4\nUNLIT")
})

test("a page or a call is one row with whom it is for", () => {
  const s = all([{ type: "page", mode: "pocsag", title: "1000 | function 0 | 1200 baud", text: "0123", at_ms: 0 }, { type: "page", mode: "ale-2g", title: "TO K1ABC | THIS IS N0CALL", text: "", at_ms: 1000 }])
  assert.deepEqual(s.rows.map((r) => [r.mode, r.open, r.text]), [["pocsag", false, "0123"], ["ale-2g", false, ""]])
  assert.equal(rowLine(s.rows[0]!), "00:00:00  pocsag  1000 | function 0 | 1200 baud\n0123")
})

test("a first look is filled in where it stands, and says nothing about what is clear", () => {
  const look = (early: boolean, ids: number[]): Heard => ({
    type: "period", mode: "ft8", start_ms: 15000, width_hz: 50, left_out: false, early,
    messages: ids.map((id) => ({ ...HOW, early: id === 7, id, text: `K1ABC K1ABD ${id}`, snr_db: early ? -3 : -4, dt_s: 0, freq_hz: 100 * id })),
  })
  const first = all([look(true, [7])])
  assert.deepEqual([first.rows.length, first.signals.length, first.period, first.heard], [1, 1, null, []])
  const s = hear(sent(first, 28000, 1000, "ft8", "K1ABD K1ABC FN31"), look(false, [5, 7]))
  assert.deepEqual(s.rows.map((r) => [r.key, r.signal, r.snrDb]), [[1, 7, -4], [3, 5, -4], [2, null, null]])
  assert.deepEqual([s.period!.count, s.heard], [2, [15000]])
  assert.equal(howText(s.rows[0]!.how!).marks, "E")
  assert.equal(howText({ ...HOW, guessed: true, subtracted: true }).marks, "SG")
  assert.match(howText(HOW).words, /^Clarity 50 of 100$/)
})

test("the place to send is judged by the last even and odd period", () => {
  const period = (n: number, hz: number[]): Heard => ({
    type: "period", mode: "ft8", start_ms: n * 15000, width_hz: 50, left_out: false, early: false,
    messages: hz.map((freq_hz, k) => ({ ...HOW, id: 10 * n + k, text: "CQ K1ABC FN31", snr_db: -12, dt_s: 0, freq_hz })),
  })
  const at = (s: Decodes, lowHz = 1000) => slotsAt(s, 15000, lowHz, lowHz + 50)
  assert.deepEqual(at(EMPTY), { even: null, odd: null })
  assert.equal(slotsText(at(EMPTY)), "")
  const one = all([period(2, [1040])])
  assert.deepEqual(at(one), { even: true, odd: null })
  assert.equal(slotsText(at(one)), "Even periods in use, odd not heard yet")
  const two = all([period(3, [1100])], one)
  assert.deepEqual([at(two), at(two, 1060), at(two, 500)], [{ even: true, odd: false }, { even: true, odd: true }, { even: false, odd: false }])
  assert.equal(slotsText(at(two, 500)), "Free in even and odd periods")
  // An older use does not count, and a period that was missed says nothing.
  assert.deepEqual(at(all([period(4, [])], two)), { even: false, odd: false })
  assert.deepEqual(at(all([period(5, [])], one)), { even: null, odd: false })
  assert.equal(withoutOld(all([period(4, [900])], two), 15000).rows.length, 2)
})

test("old text goes and what still talks stays", () => {
  const s = all([signal(1, 820), text(1, "CQ\r\nDE"), signal(2, 1240), text(2, "73\r\n"), { type: "lost", id: 2 }, { type: "gap", samples: 1 }])
  assert.deepEqual(withoutOld(s, null).rows.map((r) => r.text), ["CQ", "DE"])
})

test("a NAVTEX message keeps the frequency it began on", () => {
  const news = (state: "receiving" | "complete", radioHz?: number) => ({ type: "navtex" as const, message: 1, title: "T", text: "GALE", state, repeat: false, started_ms: 0, ...(radioHz && { radioHz }) })
  const s = hear(hear(EMPTY, news("receiving", 518_000)), news("complete", 490_000))
  assert.deepEqual([s.rows.length, s.rows[0]!.radioHz, rowLine(s.rows[0]!).includes("518.0 kHz")], [1, 518_000, true])
  assert.equal(hear(hear(EMPTY, news("receiving")), news("complete", 490_000)).rows[0]!.radioHz, undefined)
})
