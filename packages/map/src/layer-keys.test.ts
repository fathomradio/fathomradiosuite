import assert from "node:assert/strict"
import { test } from "node:test"

import { layerHelp, layerOf } from "./layer-keys.ts"

const layers = [{ name: "Worked" }, { name: "Spots" }]

test("1 to 9 name the layers in their order, and nothing else does", () => {
  assert.equal(layerOf("1", layers), layers[0])
  assert.equal(layerOf("2", layers), layers[1])
  for (const key of ["3", "0", "a", "+", "12", "ArrowUp"]) assert.equal(layerOf(key, layers), undefined, key)
})

test("the label says which key is which", () => {
  assert.equal(layerHelp(layers), " 1 Worked, 2 Spots: turn a layer on or off.")
  assert.equal(layerHelp([]), "")
  assert.equal(layerHelp(Array.from({ length: 12 }, () => ({ name: "x" }))).match(/x/g)?.length, 9)
})
