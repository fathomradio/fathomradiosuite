import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"

import { overlayOf, pictureOf } from "./picture-names.ts"

test("every symbol of the reference has a picture", () => {
  const source = readFileSync(new URL("../crates/fathomdigital-modes/src/packet/symbols.rs", import.meta.url), "utf8")
  const names = [...source.matchAll(/^ {4}\('\\?.', "([^"]+)"\),$/gm)].map((m) => m[1]!)
  assert.ok(names.length > 120, String(names.length))
  assert.deepEqual(names.filter((name) => !pictureOf(name)), [])
  assert.notEqual(pictureOf("Truck stop"), undefined)
  assert.equal(pictureOf("Nothing known"), undefined)
})

test("the character over a symbol is told from its name", () => {
  assert.equal(overlayOf("Digipeater 1"), "1")
  assert.equal(overlayOf("Gateway R"), "R")
  assert.equal(overlayOf("Circle 7"), "7")
  assert.equal(overlayOf("Mic-E repeater"), undefined)
  assert.equal(overlayOf("TCP/IP station"), undefined)
})
