import assert from "node:assert/strict"
import { test } from "node:test"

import { DEFAULTS, isLocal, parseSettings, readingOf, sourceOf } from "./settings.ts"

test("stored settings come back, and anything odd is the default", () => {
  assert.deepEqual(parseSettings(null), DEFAULTS)
  assert.deepEqual(parseSettings("nonsense"), DEFAULTS)
  const own = { ...DEFAULTS, source: "stream" as const, mode: "psk63", centerHz: 1500, running: true, files: true, topHz: 4000 }
  assert.deepEqual(parseSettings(JSON.stringify(own)), own)
  const odd = { source: "ftp", mode: "ft8", centerHz: 9e9, stream: "192.0.2.1:7312", modem: 3, topHz: 1, running: "yes" }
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
  assert.deepEqual(readingOf({ ...DEFAULTS, mode: "rtty-45", centerHz: 2210 }), { kind: "one", mode: "rtty-45", center_hz: 2210, shift_hz: null, reverse: false })
})
