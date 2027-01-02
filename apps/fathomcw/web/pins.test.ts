import assert from "node:assert/strict"
import test from "node:test"
import { CALLING, bandPlanFor } from "./src/bandplan.ts"
import { NCDXF } from "./src/beacons.ts"
import { deleteRow, followChannels, rowText, stillDeleted, togglePin, type CopyEntry } from "./src/copy-pane.ts"
import type { Channel } from "./src/types.ts"

const channel = (id: number, frequencyHz: number, text: string): Channel => ({ id, frequencyHz, text, wpm: 20, snrDb: 12, callsigns: [] })
/** A dial of 14025 kHz, and one 500 Hz higher. */
const low = (hz: number) => 14_025_000 + hz
const high = (hz: number) => 14_025_500 + hz

test("a pinned row outlives its signal and a retune, and carries on when it returns", () => {
  let rows = followChannels([], [channel(1, 700, "CQ DE K1ABC"), channel(2, 1500, "TU")], false, low)
  rows = togglePin(rows, rows[0])
  // Both stop, and another station starts elsewhere under the same id.
  rows = followChannels(rows, [channel(1, 2400, "QRZ")], false, low)
  assert.deepEqual(rows.map((r) => [r.pinned, r.gone, r.text]), [[true, true, "CQ DE K1ABC"], [false, false, "QRZ"]])
  // After a retune the same station is 500 Hz lower in the audio, with a new decoder.
  rows = followChannels(rows, [channel(7, 210, "K1ABC K")], false, high)
  assert.equal(rows.length, 1)
  assert.deepEqual([rows[0].id, rows[0].gone, rows[0].pinned], [7, false, true])
  assert.equal(rowText(rows[0]), "CQ DE K1ABC K1ABC K")
  // More text does not repeat what came before.
  rows = followChannels(rows, [channel(7, 210, "K1ABC K 599")], false, high)
  assert.equal(rowText(rows[0]), "CQ DE K1ABC K1ABC K 599")
})

test("a dial reading that lags behind a retune does not split a pinned row", () => {
  let rows = followChannels([], [channel(1, 700, "CQ DE K1ABC K1ABC")], false, low)
  rows = togglePin(rows, rows[0])
  rows = followChannels(rows, [channel(1, 200, "CQ DE K1ABC K1ABC K")], false, low)
  rows = followChannels(rows, [channel(1, 200, "CQ DE K1ABC K1ABC K")], false, high)
  assert.deepEqual(rows.map((r) => [rowText(r), r.gone, r.rfHz]), [["CQ DE K1ABC K1ABC K", false, 14_025_700]])
})

test("unpinning a row without a signal lets it go, and with one keeps it as an ordinary row", () => {
  let rows = followChannels([], [channel(1, 700, "CQ"), channel(2, 1500, "TU")], false, low)
  rows = togglePin(togglePin(rows, rows[0]), rows[1])
  rows = followChannels(rows, [channel(2, 1500, "TU 73")], false, low)
  const [gone, here] = rows
  assert.deepEqual([gone.gone, here.gone], [true, false])
  rows = togglePin(togglePin(rows, gone), here)
  assert.deepEqual(rows.map((r: CopyEntry) => [r.text, r.pinned]), [["TU 73", false]])
})

test("a deleted row stays away until its signal ends and another starts", () => {
  const on = [channel(1, 700, "CQ DE K1ABC")]
  let rows = followChannels([], on, false, low)
  let deleted = [{ id: rows[0].id, rfHz: rows[0].rfHz }]
  rows = deleteRow(rows, rows[0])
  assert.equal(followChannels(rows, on, false, low, deleted).length, 0)
  assert.equal(stillDeleted(deleted, on, low), deleted)
  deleted = stillDeleted(deleted, [], low)
  assert.deepEqual(deleted, [])
  assert.equal(followChannels(rows, [channel(3, 705, "K1ABC")], false, low, deleted)[0].text, "K1ABC")
})

test("every band has a calling preset inside it, and the ones without an agreed frequency say so", () => {
  assert.deepEqual(CALLING.map((p) => p.band), ["160", "80", "60", "40", "30", "20", "17", "15", "12", "10", "6", "2"])
  assert.deepEqual(CALLING.filter((p) => p.note.includes("No low-power")).map((p) => p.band), ["60", "6", "2"])
  assert.equal(CALLING.find((p) => p.band === "20")!.khz, 14_060)
  assert.equal(bandPlanFor("r2").filter((m) => m.kind === "beacon").length, NCDXF.length)
})
