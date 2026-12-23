import assert from "node:assert/strict"
import { test } from "node:test"

import { clockText, DEFAULTS, recordingName, fileName, isLocal, modeChange, orderOf, otherTurn, parseSettings, periodAt, readingOf, sourceOf, whyNotSend } from "./settings.ts"

test("stored settings come back, and anything odd is the default", () => {
  assert.deepEqual(parseSettings(null), DEFAULTS)
  assert.deepEqual(parseSettings("nonsense"), DEFAULTS)
  const own = { ...DEFAULTS, source: "stream" as const, mode: "psk63", centerHz: 1500, depth: "deep" as const, turn: "odd" as const, running: true, files: true, topHz: 4000, output: { kind: "device" as const, name: "Radio" }, rigctld: "127.0.0.1:4532", maxTxS: 120 }
  assert.deepEqual(parseSettings(JSON.stringify(own)), own)
  const odd = { source: "ftp", mode: "jt65", depth: "all", centerHz: 9e9, stream: "192.0.2.1:7312", modem: 3, topHz: 1, running: "yes", output: { kind: "file" }, rigctld: "192.0.2.1:4532", maxTxS: 9999 }
  assert.deepEqual(parseSettings(JSON.stringify(odd)), DEFAULTS)
})

test("only this computer can be named", () => {
  assert.ok(isLocal("127.0.0.1:8303") && isLocal("localhost:7312") && isLocal("[::1]:7312"))
  assert.ok(!isLocal("192.0.2.1:8303") && !isLocal("127.0.0.1") && !isLocal("127.0.0.1:99999"))
})

test("a choice becomes what the receiver is asked for", () => {
  assert.deepEqual(sourceOf({ ...DEFAULTS, source: "stream", stream: "localhost:7312" }), { kind: "stream", addr: "127.0.0.1:7312" })
  assert.deepEqual(sourceOf(DEFAULTS), { kind: "device", name: null })
  assert.deepEqual(readingOf(DEFAULTS), { kind: "find_psk" })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "packet-300" }), { kind: "packet", mode: "packet-300" })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "ft4", depth: "fast" }), { kind: "periods", mode: "ft4", depth: "fast", clock_ms: 0, focus_hz: DEFAULTS.centerHz - (4 * 12000) / 576 / 2 })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "rtty-45", centerHz: 2210 }), { kind: "one", mode: "rtty-45", center_hz: 2210, shift_hz: null, reverse: false })
})

test("nothing is sent until a mode, a place and an output are chosen", () => {
  const ready = { ...DEFAULTS, mode: "psk31", output: { kind: "default" as const } }
  assert.equal(whyNotSend(ready, "CQ"), null)
  assert.match(whyNotSend(DEFAULTS, "CQ")!, /one mode/)
  assert.match(whyNotSend({ ...ready, mode: "packet-1200" }, "CQ")!, /one mode/)
  assert.equal(whyNotSend({ ...ready, mode: "ft8" }, "CQ K1ABC FN31"), null)
  assert.match(whyNotSend({ ...ready, mode: "ft8", source: "test", running: true }, "CQ")!, /Test signals/)
  assert.equal(orderOf({ ...ready, mode: "ft4", turn: "odd" }, "CQ")!.turn, "odd")
  assert.deepEqual([otherTurn("ft8", 0), otherTurn("ft8", 15000), otherTurn("ft4", 52500)], ["odd", "even", "even"])
  assert.match(whyNotSend({ ...ready, output: null }, "CQ")!, /sound output/)
  assert.match(whyNotSend({ ...ready, source: "test", running: true }, "CQ")!, /Test signals/)
  assert.equal(orderOf(ready, " \n"), null)
  assert.deepEqual(orderOf({ ...ready, rigctld: "localhost:4532" }, "CQ"), {
    text: "CQ", mode: "psk31", center_hz: 1000, reverse: false, turn: "next", clock_ms: 0, output: { kind: "default" }, rigctld: "127.0.0.1:4532", max_tx_s: 60,
  })
})

test("safety broadcasts are read at their usual place and never sent", () => {
  const s = { ...DEFAULTS, ...modeChange("navtex"), output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s), { kind: "broadcast", mode: "navtex", center_hz: 1700, reverse: false })
  assert.match(whyNotSend(s, "TEST")!, /only received/)
  assert.equal(orderOf(s, "TEST"), null)
})

test("pages are received and never sent", () => {
  const s = { ...DEFAULTS, mode: "pocsag", output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s), { kind: "pages" })
  assert.equal(orderOf(s, "hello"), null)
})

test("a clock that is wrong moves the periods and only their messages", () => {
  const s = { ...DEFAULTS, mode: "ft8", output: { kind: "default" as const } }
  assert.deepEqual(readingOf(s, -1400), { kind: "periods", mode: "ft8", depth: "normal", clock_ms: -1400, focus_hz: s.centerHz - 25 })
  assert.equal(orderOf(s, "CQ K1ABC FN31", -1400)!.clock_ms, -1400)
  assert.equal(orderOf({ ...s, mode: "psk31" }, "CQ", -1400)!.clock_ms, 0)
  assert.deepEqual(periodAt("ft8", 15000, 0), { turn: "odd", part: 0, secondsLeft: 15 })
  assert.deepEqual(periodAt("ft8", 15000, -1500), { turn: "even", part: 0.9, secondsLeft: 2 })
})

test("a recording is named by its time", () => {
  assert.equal(recordingName(Date.UTC(2026, 11, 23, 20, 9, 15, 123)), "digital-20261223T200915Z.wav")
  assert.deepEqual([clockText(62.9), clockText(3723)], ["1:02", "1:02:03"])
  assert.deepEqual([fileName("/home/a/b.wav"), fileName("C:\\x\\b.wav"), fileName("b.wav")], ["b.wav", "b.wav", "b.wav"])
  assert.deepEqual([parseSettings('{"recordMin":7}').recordMin, parseSettings('{"recordMin":30}').recordMin], [60, 30])
  assert.deepEqual([parseSettings("{}").share, parseSettings('{"share":true}').share], [false, true])
})
