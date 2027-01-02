import assert from "node:assert/strict"
import { test } from "node:test"

import { Occupancy, type BandMarker } from "@fathom/waterfall"
import { hearBand, loggerMarkOf, readBandMarkers, sameMarkers, unheard } from "./src/band-markers.ts"
import { ColumnRing } from "./src/column-ring.ts"
import { labelDetail, labelWidthPx } from "./src/stations.ts"

const marker = (call: string, freq_hz: number): BandMarker => ({ call, freq_hz, heard_ms: 1, sources: ["rbn"], note: "new park, US-9998" })

test("a station that is copied here has one label", () => {
  const list = [marker("K1AMXT", 14_025_100), marker("W1AMXY", 14_030_000)]
  const marks = [{ call: "K1AMXT", rfHz: 14_025_000 }, { call: "", rfHz: 14_030_000 }]
  assert.equal(loggerMarkOf(marks[0], list)?.note, "new park, US-9998")
  assert.equal(loggerMarkOf(marks[1], list), undefined)
  assert.deepEqual(unheard(list, marks).map((m) => m.call), ["W1AMXY"])
  assert.equal(unheard(list, [{ call: "K1AMXT", rfHz: 14_035_000 }]).length, 2, "it moved")
  assert.ok(sameMarkers(list, structuredClone(list)) && !sameMarkers(list, []))
})

test("the list comes from the desktop shell, and a browser has none", async () => {
  assert.deepEqual(await readBandMarkers(), [])
  const list = [marker("K1AMXT", 14_025_000)]
  Object.assign(globalThis, { __TAURI__: { core: { invoke: async (command: string) => (command === "band_markers" ? list : null) } } })
  assert.deepEqual(await readBandMarkers(), list)
  Reflect.deleteProperty(globalThis, "__TAURI__")
})

test("the use of the band goes by frequency on the air, on either sideband", () => {
  for (const sign of [1, -1]) {
    const use = new Occupancy()
    const ring = new ColumnRing()
    ring.reset(300, 50)
    const spec = { bins: 300, binHz: 10, freqMinHz: 0, ring }
    const row = new Uint8Array(300).fill(20)
    row.fill(200, 99, 102)
    let seen = 0
    for (let n = 0; n < 900; n += 1) {
      ring.push(row)
      seen = hearBand(use, spec, (hz) => 14_000_000 + sign * hz, { lowHz: 300, highHz: 2700 }, seen, 1000 + n * 100)
    }
    assert.equal(seen, 900)
    assert.ok(use.share(14_000_000 + sign * 1000)! > 0.9)
    assert.equal(use.share(14_000_000 + sign * 2000), 0)
    assert.equal(use.share(14_000_000 + sign * 2900), null, "outside of the filter")
  }
})

test("a label has room for speed and strength", () => {
  assert.equal(labelDetail({ wpm: 24.6, snrDb: 17.2 }), "25 WPM 17 dB")
  const mark = { call: "K1AMXT", doing: "" as const }
  assert.ok(labelWidthPx(mark, false, "25 WPM 17 dB") > labelWidthPx(mark) + 80)
})
