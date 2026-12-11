import { test } from "node:test"
import assert from "node:assert/strict"
import { searchModels, wantsCivAddress, type RigModel } from "./src/rig-models.ts"

const rows: RigModel[] = [
  { id: 1, maker: "Hamlib", model: "Dummy", version: "1", status: "Stable" },
  { id: 2, maker: "Hamlib", model: "NET rigctl", version: "1", status: "Stable" },
  { id: 2014, maker: "Kenwood", model: "TS-2000", version: "1", status: "Stable" },
  { id: 3073, maker: "Icom", model: "IC-7300", version: "1", status: "Stable" },
  { id: 3085, maker: "Icom", model: "IC-705", version: "1", status: "Stable" },
  { id: 3999, maker: "Icom", model: "IC-7300 Test", version: "1", status: "Alpha" },
  { id: 1035, maker: "Yaesu", model: "FT-991", version: "1", status: "Beta" },
]

test("search by maker, model, number, and without punctuation", () => {
  assert.deepEqual(searchModels(rows, "icom").map((row) => row.id).sort(), [3073, 3085, 3999])
  assert.equal(searchModels(rows, "ic7300")[0].id, 3073)
  assert.equal(searchModels(rows, "IC-7300")[0].id, 3073)
  assert.equal(searchModels(rows, "3073")[0].id, 3073)
  assert.equal(searchModels(rows, "yaesu 991")[0].id, 1035)
  assert.equal(searchModels(rows, "ts-2000")[0].id, 2014)
  assert.deepEqual(searchModels(rows, "nothing like it"), [])
  assert.equal(searchModels(rows, "").length, rows.length)
  assert.equal(searchModels(rows, "", 3).length, 3)
})

test("CI-V address only for Icom", () => {
  assert.equal(wantsCivAddress(rows[3]), true)
  assert.equal(wantsCivAddress(rows[2]), false)
  assert.equal(wantsCivAddress(undefined), false)
})
