import assert from "node:assert/strict"
import { test } from "node:test"

import type { FileView } from "./api.ts"
import { logFileNote, joined } from "./logfiles.ts"

const file: FileView = { path: "/a.adi", name: "a", atStart: false, onConnect: false, onChange: false, toolbar: false, add: false, send: false, contacts: null, missing: 0, unread: 0, readMs: null, problem: null, service: null, fetchedMs: null }

test("a log file says what was read from it", () => {
  assert.equal(logFileNote(file), "Not loaded")
  assert.equal(logFileNote({ ...file, contacts: 1 }), "1 contact, all in this log")
  assert.equal(logFileNote({ ...file, contacts: 12, missing: 3, unread: 1 }), "12 contacts, 3 not in this log, 1 record could not be read")
  assert.equal(logFileNote({ ...file, service: "qrz", contacts: 2, fetchedMs: Date.UTC(2026, 11, 17, 19, 44) }), "2 contacts, all in this log, fetched 2026-12-17 19:44 UTC")
})

test("only an app that joins loads files", () => {
  assert.ok(joined([], ["fathomcw"]))
  assert.ok(!joined(["fathomcw"], []))
  assert.ok(!joined(["fathomcw"], ["fathomcw"]))
})
