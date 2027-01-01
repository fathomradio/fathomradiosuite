// SPDX-License-Identifier: GPL-2.0-or-later
import assert from "node:assert/strict"
import { test } from "node:test"

import { clockText } from "./clock.ts"
import { findTerms, TERMS } from "./terms.ts"
import { appKey } from "./app-key.ts"

const key = (key: string, more = {}) => ({ key, ctrlKey: false, metaKey: false, altKey: false, defaultPrevented: false, isComposing: false, ...more })

test("the clock says which time it shows", () => {
  const at = Date.UTC(2026, 0, 2, 3, 4, 5)
  assert.equal(clockText(at), "03:04:05 UTC")
  assert.equal(clockText(at, { seconds: false }), "03:04 UTC")
  assert.match(clockText(at, { local: true }), / local$/)
})

test("S and ? open Settings and Help, but not while typing or with another key held", () => {
  assert.equal(appKey(key("s"), false), "settings")
  assert.equal(appKey(key("S"), false), "settings")
  assert.equal(appKey(key("?"), false), "help")
  assert.equal(appKey(key("s"), true), null)
  assert.equal(appKey(key("s", { ctrlKey: true }), false), null)
  assert.equal(appKey(key("s", { defaultPrevented: true }), false), null)
  assert.equal(appKey(key("x"), false), null)
})

test("the radio terms are in order, once each, and found by word or meaning", () => {
  const words = TERMS.map(([w]) => w)
  assert.deepEqual(words, [...words].sort((a, b) => a.localeCompare(b, "en", { sensitivity: "base" })))
  assert.equal(new Set(words).size, words.length)
  assert.equal(findTerms("ptt")[0]![0], "PTT")
  assert.ok(findTerms("morse").some(([w]) => w === "CW"))
  assert.deepEqual(findTerms("zzz"), [])
})
