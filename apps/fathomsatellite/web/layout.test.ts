import assert from "node:assert/strict"
import { test } from "node:test"
import { across, horizonView } from "./horizon.ts"
import { DEFAULT_PANELS, DEFAULT_ROWS, moveRow, parsePanels, parseRows } from "./layout.ts"
import type { Pass } from "./passes.ts"

test("rows move by one and stop at the edges", () => {
  const ids = (rows: { id: string }[]) => rows.map(r => r.id)
  const down = moveRow(DEFAULT_ROWS, "azimuth", 1)
  assert.deepEqual(ids(down).slice(0, 3), ["elevation", "azimuth", "range"])
  assert.deepEqual(moveRow(down, "azimuth", -1), DEFAULT_ROWS)
  assert.deepEqual(moveRow(DEFAULT_ROWS, "azimuth", -1), DEFAULT_ROWS)
  assert.deepEqual(moveRow(DEFAULT_ROWS, "coverage", 1), DEFAULT_ROWS)
})

test("stored rows keep their order, and unknown, double and missing ones are put right", () => {
  const rows = parseRows([{ id: "sky", shown: false, look: "amber" }, { id: "gone" }, null, { id: "sky" }, { id: "range", look: "pink" }])
  assert.deepEqual(rows.slice(0, 2), [{ id: "sky", shown: false, look: "amber" }, { id: "range", shown: true, look: "plain" }])
  assert.equal(rows.length, DEFAULT_ROWS.length)
  assert.deepEqual(parseRows("x"), DEFAULT_ROWS)
  assert.deepEqual(parsePanels({ map: false, sky: 1 }), { ...DEFAULT_PANELS, map: false })
})

test("the horizon view follows a pass over north without a jump", () => {
  const sky = (azimuths: number[]): Pass["sky"] => azimuths.map((az, i) => [i, az, 10])
  const north = horizonView(sky([320, 350, 10, 40]))
  assert.equal(north.lines.length, 1)
  assert.deepEqual([north.from, north.width], [305, 110])
  assert.deepEqual(north.lines[0]!.map(p => p[0]), [15, 45, 65, 95])
  assert.equal(across(north, 0), 55)
  assert.equal(across(north, 180), undefined)
  // The other way round, and a short pass, which still gets a quarter of it.
  assert.deepEqual(horizonView(sky([40, 10, 350, 320])).from, 305)
  assert.deepEqual([horizonView(sky([90, 100])).from, horizonView(sky([90, 100])).width], [50, 90])
  // Nearly all the way round stays within one turn.
  const wide = horizonView(sky([0, 90, 180, 270, 355]))
  assert.equal(wide.width, 360)
  assert.ok(wide.lines.flat().every(([x]) => x >= 0 && x <= 360))
})
