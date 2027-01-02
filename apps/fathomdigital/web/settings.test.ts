import assert from "node:assert/strict"
import { test } from "node:test"

import { topsOf, changed, hasOwnSound, ownSound, clockText, DEFAULTS, textName, recordingName, fileName, isLocal, modeChange, passChange, orderOf, otherTurn, parseSettings, periodAt, readingOf, readingSince, taking, unnamed, readyFor, sourceOf, percentOf, whyNotPicture, whyNotSend, widthOf, type Settings } from "./settings.ts"

test("stored settings come back, and anything odd is the default", () => {
  assert.deepEqual(parseSettings(null), DEFAULTS)
  assert.deepEqual(parseSettings("nonsense"), DEFAULTS)
  const own = { ...DEFAULTS, source: "stream" as const, mode: "psk63", centerHz: 1500, depth: "deep" as const, turn: "odd" as const, running: true, files: true, topHz: 4000, output: { kind: "device" as const, name: "Radio" }, rigctld: "127.0.0.1:4532", maxTxS: 120 }
  assert.deepEqual(parseSettings(JSON.stringify(own)), own)
  const odd = { source: "ftp", mode: "jt65", depth: "all", centerHz: 9e9, stream: "192.0.2.1:7312", modem: 3, topHz: 1, running: "yes", output: { kind: "file" }, rigctld: "192.0.2.1:4532", maxTxS: 9999 }
  assert.deepEqual(parseSettings(JSON.stringify(odd)), DEFAULTS)
})

test("a text without the callsign is pointed out", () => {
  assert.equal(unnamed("  ", "N0CALL"), null)
  assert.equal(unnamed("cq de n0call k", "N0CALL "), null)
  assert.match(unnamed("TU 73", "N0CALL")!, /not in this text/)
  assert.match(unnamed("TU 73", undefined)!, /not set/)
})

test("only this computer can be named", () => {
  assert.ok(isLocal("127.0.0.1:8303") && isLocal("localhost:7312") && isLocal("[::1]:7312"))
  assert.ok(!isLocal("192.0.2.1:8303") && !isLocal("127.0.0.1") && !isLocal("127.0.0.1:99999"))
})

test("a choice becomes what the receiver is asked for", () => {
  assert.deepEqual(sourceOf({ ...DEFAULTS, source: "stream", stream: "localhost:7312" }), { kind: "stream", addr: "127.0.0.1:7312" })
  assert.deepEqual(sourceOf({ ...DEFAULTS, source: "stream", streamName: "40 m" }), { kind: "named", name: "40 m" })
  assert.deepEqual(sourceOf(DEFAULTS), { kind: "device", name: null })
  assert.deepEqual(readingOf(DEFAULTS), { kind: "find_psk" })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "hell", centerHz: 120 }), { kind: "letters", mode: "hell", center_hz: 200 })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "hell-cmt", centerHz: 900 }), { kind: "letters", mode: "hell-cmt", center_hz: 900 })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "find_tones", reverse: true }), { kind: "find_tones", reverse: true })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "packet-300" }), { kind: "packet", mode: "packet-300", center_hz: null })
  assert.deepEqual(readingOf(changed(DEFAULTS, { mode: "bpsk-1200" })), { kind: "packet", mode: "bpsk-1200", center_hz: 1500 })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "ft4", depth: "fast" }), { kind: "periods", mode: "ft4", depth: "fast", clock_ms: 0, focus_hz: DEFAULTS.centerHz - (4 * 12000) / 576 / 2, top_hz: null, expect: { other: null, contest: null } })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "rtty-45", centerHz: 2210 }), { kind: "one", mode: "rtty-45", center_hz: 2210, shift_hz: null, reverse: false })
})

test("nothing is sent until a mode, a place and an output are chosen", () => {
  const ready = { ...DEFAULTS, mode: "psk31", output: { kind: "default" as const } }
  assert.equal(whyNotSend(ready, "CQ"), null)
  assert.match(whyNotSend(DEFAULTS, "CQ")!, /one mode/)
  assert.match(whyNotSend({ ...ready, mode: "packet-1200" }, "CQ")!, /open Mail/)
  assert.equal(whyNotSend({ ...ready, mode: "ft8" }, "CQ K1ABC FN31"), null)
  assert.match(whyNotSend({ ...ready, mode: "ft8", source: "test", running: true }, "CQ")!, /Test signals/)
  assert.equal(orderOf({ ...ready, mode: "ft4", turn: "odd" }, "CQ")!.turn, "odd")
  assert.deepEqual([otherTurn("ft8", 0), otherTurn("ft8", 15000), otherTurn("ft4", 52500)], ["odd", "even", "even"])
  assert.match(whyNotSend({ ...ready, output: null }, "CQ")!, /audio output/)
  assert.match(whyNotSend({ ...ready, source: "test", running: true }, "CQ")!, /Test signals/)
  assert.equal(orderOf(ready, " \n"), null)
  assert.deepEqual(orderOf({ ...ready, rigctld: "localhost:4532" }, "CQ"), {
    text: "CQ", mode: "psk31", center_hz: 1000, reverse: false, turn: "next", clock_ms: 0, output: { kind: "default" }, rigctld: "127.0.0.1:4532", max_tx_s: 60,
  })
})

test("an announced signal is read from its start, until something else is chosen", () => {
  const offer = { mode: "olivia-8-250", centerHz: 1499, reverse: true, sinceMs: 77 }
  const s = changed(DEFAULTS, taking(offer))
  assert.deepEqual(readingSince(readingOf(s), offer), { kind: "one", mode: "olivia-8-250", center_hz: 1499, shift_hz: null, reverse: true, since_ms: 77 })
  assert.equal("since_ms" in readingSince(readingOf({ ...s, centerHz: 1500 }), offer), false)
  assert.equal("since_ms" in readingSince(readingOf(s), null), false)
  // Every mode that the list names and is read here can be chosen.
  assert.equal(changed(DEFAULTS, taking({ ...offer, mode: "sstv" })).centerHz, DEFAULTS.centerHz)
})

test("the mode ID goes before a message only when that is on", () => {
  const s = { ...DEFAULTS, mode: "psk31", output: { kind: "default" as const }, announce: true }
  assert.equal(orderOf(s, "CQ")!.announce, true)
  assert.equal(orderOf({ ...s, mode: "ft8" }, "CQ")!.announce, undefined)
  assert.equal(parseSettings(JSON.stringify(s)).announce, true)
})

test("JS8 is sent from the next period on, whatever the turn was", () => {
  const s = { ...DEFAULTS, mode: "js8-fast", turn: "odd" as const, output: { kind: "default" as const } }
  const order = orderOf(s, "N0CALL FN31: CQ CQ CQ")
  assert.equal(order?.turn, "next")
  assert.equal(order?.center_hz, s.centerHz)
  assert.equal(widthOf("js8-turbo"), 160)
})

test("safety broadcasts are read at their usual place and never sent", () => {
  const s = { ...DEFAULTS, ...modeChange("navtex"), output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s), { kind: "broadcast", mode: "navtex", center_hz: 1700, reverse: false })
  assert.match(whyNotSend(s, "TEST")!, /receive only/)
  assert.equal(orderOf(s, "TEST"), null)
})

test("pages are received and never sent", () => {
  const s = { ...DEFAULTS, mode: "pocsag", output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s), { kind: "pages" })
  assert.equal(orderOf(s, "hello"), null)
})

test("calls between ALE stations are received and never sent", () => {
  const s = { ...DEFAULTS, mode: "ale-2g", output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s), { kind: "calls" })
  assert.match(whyNotSend(s, "TEST")!, /receive only/)
  assert.equal(orderOf(s, "TEST"), null)
})

test("DominoEX, THOR, MFSK, Olivia and Contestia are read and sent at a chosen place", () => {
  for (const mode of ["dominoex-4", "dominoex-22", "thor-11", "mfsk4", "mfsk16", "mfsk64", "olivia-4-125", "olivia-32-1000", "contestia-8-250"]) {
    const s = { ...DEFAULTS, mode, centerHz: 1500, output: { kind: "default" as const } }
    assert.deepEqual(readingOf(s), { kind: "one", mode, center_hz: 1500, shift_hz: null, reverse: false })
    assert.equal(whyNotSend(s, "CQ"), null)
  }
})

test("MT63 begins at 500 Hz, and a place that it does not fit in is moved", () => {
  let s = changed({ ...DEFAULTS, output: { kind: "default" as const } }, { mode: "mt63-1000-long" })
  assert.equal(s.centerHz, 1000)
  s = changed(s, { mode: "mt63-2000-short" })
  assert.equal(s.centerHz, 1500)
  assert.equal(orderOf({ ...s, centerHz: 300 }, "CQ")?.center_hz, 1050)
  const reading = readingOf({ ...s, centerHz: 300 })
  assert.equal(reading.kind === "one" && reading.center_hz, 1050)
})

test("telemetry is received and never sent", () => {
  const s = { ...DEFAULTS, mode: "funcube", output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s), { kind: "telemetry" })
  assert.match(whyNotSend(s, "TEST")!, /receive only/)
  assert.equal(orderOf(s, "TEST"), null)
  assert.equal(passChange({ ...DEFAULTS, followPass: true }, { id: "p", mode: "funcube" })?.mode, "funcube")
})

test("frames of AX.100 satellites are received and never sent, and a pass can choose them", () => {
  const s = { ...DEFAULTS, mode: "ax100", output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s), { kind: "frames" })
  assert.match(whyNotSend(s, "TEST")!, /receive only/)
  assert.equal(orderOf(s, "TEST"), null)
  assert.equal(passChange({ ...DEFAULTS, followPass: true }, { id: "p", mode: "ax100" })?.mode, "ax100")
})

test("packets of HADES satellites are received and never sent, and a pass can choose them", () => {
  const s = { ...DEFAULTS, mode: "hades", output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s), { kind: "hades" })
  assert.match(whyNotSend(s, "TEST")!, /receive only/)
  assert.equal(orderOf(s, "TEST"), null)
  assert.equal(passChange({ ...DEFAULTS, followPass: true }, { id: "p", mode: "hades" })?.mode, "hades")
})

test("the station being answered and the contest are what a message there may name", () => {
  const s = { ...DEFAULTS, mode: "ft8", contest: "roundup" as const }
  const reading = readingOf(s, 0, null, undefined, "K1ABD")
  assert.deepEqual(reading.kind === "periods" && reading.expect, { other: "K1ABD", contest: "roundup" })
})

test("a clock that is wrong moves the periods and only their messages", () => {
  const s = { ...DEFAULTS, mode: "ft8", output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s, -1400), { kind: "periods", mode: "ft8", depth: "normal", clock_ms: -1400, focus_hz: s.centerHz - 25, top_hz: null, expect: { other: null, contest: null } })
  assert.equal(orderOf(s, "CQ K1ABC FN31", -1400)!.clock_ms, -1400)
  assert.equal(orderOf({ ...s, mode: "psk31" }, "CQ", -1400)!.clock_ms, 0)
  assert.deepEqual(periodAt("ft8", 15000, 0), { turn: "odd", part: 0, secondsLeft: 15 })
  assert.deepEqual(periodAt("ft8", 15000, -1500), { turn: "even", part: 0.9, secondsLeft: 2 })
})

test("a recording is named by its time", () => {
  assert.equal(recordingName(Date.UTC(2026, 11, 23, 20, 9, 15, 123)), "digital-20261223T200915Z.wav")
  assert.match(recordingName(0, true), /\.opus$/)
  assert.deepEqual([parseSettings("{}").recordSmall, parseSettings('{"recordSmall":true}').recordSmall], [false, true])
  assert.deepEqual([clockText(62.9), clockText(3723)], ["1:02", "1:02:03"])
  assert.deepEqual([fileName("/home/a/b.wav"), fileName("C:\\x\\b.wav"), fileName("b.wav")], ["b.wav", "b.wav", "b.wav"])
  assert.deepEqual([parseSettings('{"recordMin":7}').recordMin, parseSettings('{"recordMin":30}').recordMin], [60, 30])
  assert.deepEqual([parseSettings("{}").share, parseSettings('{"share":true}').share], [false, true])
})

test("each mode keeps its place and its waterfall", () => {
  let s = changed({ ...DEFAULTS, mode: "psk31", centerHz: 1500, spanDb: 30 }, { mode: "navtex" })
  assert.deepEqual([s.centerHz, s.spanDb], [1700, 30])
  s = changed(changed(s, { centerHz: 1000, spanDb: 80 }), { mode: "psk31" })
  assert.deepEqual([s.centerHz, s.spanDb], [1500, 30])
  assert.equal(changed(s, { mode: "navtex" }).centerHz, 1000)
  // What is picked now goes before what was kept.
  assert.equal(changed(s, { mode: "navtex", centerHz: 1200 }).centerHz, 1200)
  assert.deepEqual(parseSettings(JSON.stringify(s)), s)
  assert.deepEqual(parseSettings('{"own":{"morse":{},"ft8":{"centerHz":9}, "ft4":7}}').own, { ft8: { centerHz: 1000, reverse: false, topHz: 3000, floorDb: 0, spanDb: 60 } })
})

test("saved text has a name of its own", () => {
  assert.equal(textName(0), "digital-19700101T000000Z.txt")
  assert.equal(textName(0, "FA01 / weather: ../x"), "fa01-weather-x-19700101T000000Z.txt")
})

test("a mode can have its own sound, and the others keep the shared one", () => {
  const radio = { kind: "device" as const, name: "Radio" }
  let s = changed({ ...DEFAULTS, device: "Line", output: radio }, { mode: "pocsag" })
  assert.ok(!hasOwnSound(s) && s.device === "Line")
  s = changed(s, ownSound(s, true))
  s = changed(s, { device: "Scanner", gainDb: 12, output: null })
  s = changed(parseSettings(JSON.stringify(s)), { mode: "ft8" })
  assert.deepEqual([s.device, s.gainDb, s.output, hasOwnSound(s)], ["Line", 0, radio, false])
  s = changed(s, { device: "Other" })
  s = changed(s, { mode: "pocsag" })
  assert.deepEqual([s.device, s.gainDb, s.output, hasOwnSound(s)], ["Scanner", 12, null, true])
  s = changed(s, ownSound(s, false))
  assert.deepEqual([s.device, s.gainDb, s.output, hasOwnSound(s)], ["Other", 0, radio, false])
  assert.equal(parseSettings(JSON.stringify({ gainDb: 99, sounds: { jt65: {}, ft8: 3 } })).gainDb, 0)
  assert.deepEqual(parseSettings(JSON.stringify({ sounds: { jt65: {}, ft8: 3 } })).sounds, {})
})

test("a followed pass changes the mode and gives it back", () => {
  const s: Settings = { ...DEFAULTS, mode: "ft8", followPass: true }
  const pass = { id: "p1", mode: "packet-1200" }
  assert.equal(passChange({ ...s, followPass: false }, pass), null)
  assert.equal(passChange({ ...s, source: "test" }, pass), null)
  assert.equal(passChange(s, { id: "p1", mode: "other" }), null)
  assert.equal(passChange(s, null), null)
  const up = { ...s, ...passChange(s, pass) }
  assert.deepEqual([up.mode, up.running], ["packet-1200", true])
  assert.equal(passChange(up, pass), null)
  const down = { ...up, ...passChange(up, null) }
  assert.deepEqual([down.mode, down.running, down.before], ["ft8", false, null])
  // Turned off meanwhile.
  assert.equal(passChange({ ...up, followPass: false }, pass)?.mode, "ft8")
  // Kept over a restart.
  assert.deepEqual(parseSettings(JSON.stringify(up)).before, up.before)
  assert.equal(parseSettings('{"before":{"id":"x","set":"no","mode":"ft8"}}').before, null)
  // What the operator chose stays.
  const chosen = { ...up, mode: "sstv" }
  assert.equal(passChange(chosen, pass), null)
  assert.deepEqual(passChange(chosen, null), { before: null })
  assert.equal(passChange({ ...up, running: false }, null)?.running, false)
  // The next pass begins before the last one was told to be over.
  assert.equal(passChange(up, { id: "p2", mode: "sstv" })?.mode, "ft8")
})

test("only FT8 and FT4 go above 4000 Hz, and are read as far as they are shown", () => {
  assert.deepEqual([topsOf("ft4"), topsOf("psk31")], [[3000, 4000, 6000, 9000], [3000, 4000]])
  const wide = changed({ ...DEFAULTS, mode: "ft8" }, { topHz: 9000 })
  assert.equal((readingOf(wide) as { top_hz: number }).top_hz, 9000)
  const psk = changed(wide, { mode: "psk31" })
  assert.equal(psk.topHz, 4000)
  assert.equal(changed(psk, { mode: "ft8" }).topHz, 9000)
  assert.equal(parseSettings('{"topHz":9000}').topHz, 9000)
  assert.equal(parseSettings('{"topHz":12000}').topHz, 3000)
})

test("how the waterfall is drawn is kept, and odd choices are the usual ones", () => {
  const own = { ...DEFAULTS, lowHz: 300, detail: "frequency" as const, dim: true }
  assert.deepEqual(parseSettings(JSON.stringify(own)), own)
  const { lowHz, detail, dim } = parseSettings('{"lowHz":7,"detail":"all","dim":"yes"}')
  assert.deepEqual([lowHz, detail, dim], [0, "usual", false])
})

test("a mode can listen on the radio's second dial, and sends nothing then", () => {
  let s: Settings = { ...DEFAULTS, mode: "ft8", output: { kind: "default" } }
  assert.equal(whyNotSend(s, "CQ"), null)
  s = { ...s, ...ownSound(s, true), secondDial: true }
  assert.match(whyNotSend(s, "CQ")!, /VFO B/)
  assert.match(whyNotPicture(s, 1)!, /VFO B/)
  assert.equal(orderOf(s, "CQ"), null)
  s = changed(s, { mode: "psk31" })
  assert.equal(s.secondDial, false)
  assert.equal(whyNotSend(s, "CQ"), null)
  assert.equal(changed(s, { mode: "ft8" }).secondDial, true)
  assert.equal(parseSettings(JSON.stringify(changed(s, { mode: "ft8" }))).secondDial, true)
  assert.equal(parseSettings('{"secondDial":1}').secondDial, false)
})

test("a power is 1 to 100 percent", () => {
  assert.deepEqual(["35", " 100 % ", "1"].map(percentOf), [35, 100, 1])
  for (const text of ["", "0", "101", "-5", "3.5", "5 W", "1e1"]) assert.equal(percentOf(text), null, text)
})

test("texts of other apps go out as the window sends, or are refused with its reason", () => {
  const ready: Settings = { ...DEFAULTS, mode: "psk31", centerHz: 1200, output: { kind: "default" } }
  assert.deepEqual(readyFor(ready, 0, false), { as: orderOf(ready, "text") })
  assert.match((readyFor(ready, 0, true) as { not: string }).not, /recording/)
  assert.match((readyFor({ ...ready, mode: "pocsag" }, 0, false) as { not: string }).not, /receive only/)
})

test("WSPR is read and sent in periods of two minutes, by hand", () => {
  const s = { ...DEFAULTS, mode: "wspr" }
  assert.equal(readingOf(s).kind, "periods")
  assert.deepEqual(periodAt("wspr", 150_000, 0), { turn: "odd", part: 0.25, secondsLeft: 90 })
  const ready = changed({ ...DEFAULTS, maxTxS: 120, output: { kind: "default" } }, { mode: "wspr" })
  assert.equal(orderOf(ready, "K1ABC FN31 37")!.center_hz, 1500)
  assert.match(whyNotSend({ ...ready, maxTxS: 60 }, "K1ABC FN31 37")!, /111 s/)
  assert.match(whyNotSend({ ...ready, centerHz: 1000 }, "K1ABC FN31 37")!, /1400 and 1600/)
  assert.match((readyFor(ready, 0, false) as { not: string }).not, /only from this window/)
  assert.deepEqual([parseSettings('{"powerDbm":23}').powerDbm, parseSettings('{"powerDbm":24}').powerDbm], [23, 37])
})

test("JT65, JT9 and JT4 are read and sent a minute at a time", () => {
  for (const [mode, width, center] of [["jt65-a", 178, 1000], ["jt9-h", 1780, 1000], ["jt4-g", 949, 1000], ["jt65-c", 703, 452]] as const) {
    const s = { ...DEFAULTS, mode, centerHz: center === 452 ? 200 : 1000, output: { kind: "default" as const } }
    assert.equal(readingOf(s).kind, "periods")
    assert.equal(Math.round(widthOf(mode)!), width)
    assert.deepEqual(periodAt(mode, 75_000, 0), { turn: "odd", part: 0.25, secondsLeft: 45 })
    // A wide signal starts no lower than a radio passes.
    assert.deepEqual([orderOf(s, "CQ K1ABC FN31", 500)!.center_hz, orderOf(s, "CQ K1ABC FN31", 500)!.clock_ms], [center, 500])
  }
})
