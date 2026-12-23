import assert from "node:assert/strict"
import { test } from "node:test"

import { DEFAULTS, isLocal, orderOf, parseSettings, readingOf, sourceOf, whyNotSend } from "./settings.ts"

test("stored settings come back, and anything odd is the default", () => {
  assert.deepEqual(parseSettings(null), DEFAULTS)
  assert.deepEqual(parseSettings("nonsense"), DEFAULTS)
  const own = { ...DEFAULTS, source: "stream" as const, mode: "psk63", centerHz: 1500, depth: "deep" as const, running: true, files: true, topHz: 4000, output: { kind: "device" as const, name: "Radio" }, rigctld: "127.0.0.1:4532", maxTxS: 120 }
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
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "ft4", depth: "fast" }), { kind: "periods", mode: "ft4", depth: "fast" })
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "rtty-45", centerHz: 2210 }), { kind: "one", mode: "rtty-45", center_hz: 2210, shift_hz: null, reverse: false })
})

test("nothing is sent until a mode, a place and an output are chosen", () => {
  const ready = { ...DEFAULTS, mode: "psk31", output: { kind: "default" as const } }
  assert.equal(whyNotSend(ready, "CQ"), null)
  assert.match(whyNotSend(DEFAULTS, "CQ")!, /one mode/)
  assert.match(whyNotSend({ ...ready, mode: "packet-1200" }, "CQ")!, /one mode/)
  assert.match(whyNotSend({ ...ready, mode: "ft8" }, "CQ")!, /only be received/)
  assert.match(whyNotSend({ ...ready, output: null }, "CQ")!, /sound output/)
  assert.match(whyNotSend({ ...ready, source: "test", running: true }, "CQ")!, /Test signals/)
  assert.equal(orderOf(ready, " \n"), null)
  assert.deepEqual(orderOf({ ...ready, rigctld: "localhost:4532" }, "CQ"), {
    text: "CQ", mode: "psk31", center_hz: 1000, reverse: false, output: { kind: "default" }, rigctld: "127.0.0.1:4532", max_tx_s: 60,
  })
})
