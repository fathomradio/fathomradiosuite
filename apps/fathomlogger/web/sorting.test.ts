import assert from "node:assert/strict"
import { test } from "node:test"

import { slotQuery, slotsNamed } from "./slots.ts"
import { sortRows, turned, type Sort } from "./sorting.ts"

test("a heading sorts up, down, then back, with empty rows last", () => {
  const rows = [{ v: "Zone 14", n: 1 }, { v: "", n: 2 }, { v: "Zone 5", n: 3 }, { v: "Zone 5", n: 4 }]
  const order = (sort: Sort<"v">) => sortRows(rows, sort, (r) => r.v).map((r) => r.n)
  const up = turned<"v">(null, "v")
  assert.deepEqual(order(up), [3, 4, 1, 2])
  const down = turned(up, "v")
  assert.deepEqual(order(down), [1, 3, 4, 2])
  assert.equal(turned(down, "v"), null)
  assert.deepEqual(order(null), [1, 2, 3, 4])
  assert.deepEqual(sortRows([14.074, 7.03, 144.2], { by: "v", down: false }, (n) => n), [7.03, 14.074, 144.2])
})

test("an award row is found by name and leads to its contacts", () => {
  const slot = (name: string, key: string, worked = true) => ({ name, key, worked, confirmed: false, granted: false, cells: [] })
  const list = [slot("K United States", "291"), slot("VE Canada", "1", false)]
  assert.deepEqual(slotsNamed(list, " canada ").map((s) => s.key), ["1"])
  assert.equal(slotsNamed(list, "").length, 2)
  assert.equal(slotQuery("dxcc", list[0]), "dxcc:291")
  assert.equal(slotQuery("dxcc", list[1]), null, "nothing worked, nothing to open")
  assert.equal(slotQuery("was", slot("CT", "CT")), "state:CT")
  assert.equal(slotQuery("counties", slot("CT, NEW HAVEN", "CT, NEW HAVEN")), "county:CT,_NEW_HAVEN")
  assert.equal(slotQuery("waz", slot("Zone 5", "5")), "cqz:5")
  assert.equal(slotQuery("continents", slot("EU Europe", "EU")), "cont:EU")
})
