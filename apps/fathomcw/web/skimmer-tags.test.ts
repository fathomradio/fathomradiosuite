import { test } from "node:test"
import assert from "node:assert/strict"
import { spotActivity } from "./src/spots-view.ts"
import { baseCall, markCopy } from "./src/stations.ts"
import { BAND_PLAN, addBookmark, offsetForRf, planMarksIn, readBookmarks, removeBookmark, renameBookmark } from "./src/bandplan.ts"
import { BANDS } from "./src/bands.ts"
import { DEFAULT_PREFS, readPrefs, writePrefs } from "./src/prefs.ts"
import { readSettings, writeSettings, DEFAULT_SETTINGS } from "./src/ui-settings.ts"

test("answers are tagged with who is being worked", () => {
  assert.deepEqual(spotActivity({ text: "K1AMXT DE N7AMQX 5NN TU", callsign: "N7AMQX" }), { tag: "QSO", to: "K1AMXT" })
  assert.deepEqual(spotActivity({ text: "K1AMXT/4 DE N7AMQX K", callsign: "N7AMQX" }), { tag: "QSO", to: "K1AMXT/4" })
  assert.deepEqual(spotActivity({ text: "CQ CQ DE N7AMQX N7AMQX K", callsign: "N7AMQX" }), { tag: "CQ" })
  assert.deepEqual(spotActivity({ text: "TEST N7AMQX", callsign: "N7AMQX" }), { tag: "CQ" })
  // Called CQ, then answered a caller: the newest exchange wins.
  assert.deepEqual(spotActivity({ text: "CQ DE N7AMQX K  K1AMXT DE N7AMQX 5NN", callsign: "N7AMQX" }), { tag: "QSO", to: "K1AMXT" })
  // Back to CQ after the QSO.
  assert.equal(spotActivity({ text: "K1AMXT DE N7AMQX TU  CQ DE N7AMQX", callsign: "N7AMQX" }).tag, "CQ")
  assert.equal(spotActivity({ text: "CQ DX DE VP8AXDX", callsign: "VP8AXDX" }).tag, "CQ")
  assert.equal(spotActivity({ text: "DX DE VP8AXDX", callsign: "VP8AXDX" }).tag, "DX")
  assert.equal(spotActivity({ text: "VVV VVV DE K1ABC", callsign: "K1ABC" }).tag, "BEACON")
  assert.equal(spotActivity({ text: "4U1UN", callsign: "4U1UN" }).tag, "NCDXF")
  // The other station's side of the QSO is not an answer from N7AMQX.
  assert.equal(spotActivity({ text: "N7AMQX DE K1AMXT", callsign: "N7AMQX" }).tag, "")
  assert.equal(spotActivity({ text: "5NN DE N7AMQX", callsign: "N7AMQX" }).tag, "")
})

test("portable calls keep their home call", () => {
  assert.equal(baseCall("K1AMXT/4"), "K1AMXT")
  assert.equal(baseCall("DL/K1AMXT"), "K1AMXT")
  assert.equal(baseCall("KH6/K1AMXT"), "K1AMXT")
  assert.equal(baseCall("k1amxt/p"), "K1AMXT")
  assert.equal(baseCall("K1AMXT"), "K1AMXT")
  const copy = markCopy("CQ DE K1AMXT K1AMXT/4 <SK>", ["K1AMXT/4"])
  const calls = copy.filter((s) => s.kind === "call").map((s) => s.text)
  assert.deepEqual(calls, ["K1AMXT", "K1AMXT/4"])
  assert.ok(copy.some((s) => s.kind === "cue" && s.text === "<SK>"))
})

test("band plan marks sit inside their bands", () => {
  for (const mark of BAND_PLAN) {
    assert.ok(
      BANDS.some((band) => mark.khz >= band.lowKhz && mark.khz <= band.highKhz),
      `${mark.label} ${mark.khz}`,
    )
  }
  const twenty = planMarksIn(14_000, 14_350, false).map((m) => `${m.label}@${m.khz}`)
  assert.deepEqual(twenty, ["edge@14000", "QRP@14060", "CW end@14070", "FT8@14074", "NCDXF@14100", "edge@14350"])
  assert.ok(planMarksIn(14_000, 14_350, true).some((m) => m.kind === "license" && m.khz === 14_025))
  assert.deepEqual(planMarksIn(14_000, 13_000, true), [])
})

test("bookmarks add, rename, dedupe, delete, and survive junk", () => {
  let list = addBookmark([], 7030.123, "QRP")
  list = addBookmark(list, 7003.5, "K1AMXT")
  assert.deepEqual(list.map((b) => b.khz), [7003.5, 7030.12])
  list = addBookmark(list, 7030.14, "")
  assert.equal(list.length, 2, "the same spot is renamed, not added twice")
  assert.equal(list[1].label, "7030.14 kHz")
  list = renameBookmark(list, 7003.5, "Sked with K1AMXT")
  assert.equal(list[0].label, "Sked with K1AMXT")
  list = removeBookmark(list, 7003.5)
  assert.deepEqual(list.map((b) => b.khz), [7030.14])
  assert.deepEqual(addBookmark(list, Number.NaN, "x"), list)
  assert.deepEqual(readBookmarks([{ khz: 14025, label: "run" }, { khz: "x" }, null, { khz: -1 }]), [{ khz: 14025, label: "run" }])
  assert.deepEqual(readBookmarks("nope"), [])
})

test("prefs keep bookmarks and band plan choices", () => {
  assert.equal(DEFAULT_PREFS.bandPlan, true)
  assert.equal(DEFAULT_PREFS.usEdges, false)
  const round = readPrefs(writePrefs({ ...DEFAULT_PREFS, usEdges: true, bookmarks: [{ khz: 7030, label: "QRP" }] }))
  assert.equal(round.usEdges, true)
  assert.deepEqual(round.bookmarks, [{ khz: 7030, label: "QRP" }])
  assert.deepEqual(readPrefs(JSON.stringify({ bookmarks: 5 })).bookmarks, [])
})

test("the noise blanker is off by default and saved with the decoder settings", () => {
  assert.equal(DEFAULT_SETTINGS.noiseBlanker, "off")
  assert.equal(readSettings(null).noiseBlanker, "off")
  assert.equal(readSettings(writeSettings({ ...DEFAULT_SETTINGS, noiseBlanker: "medium" })).noiseBlanker, "medium")
  assert.equal(readSettings(JSON.stringify({ noiseBlanker: "max" })).noiseBlanker, "off")
})

test("a frequency maps back to its place on the waterfall", () => {
  // USB-like: rf = dial + offset. CW-R-like: rf = dial - offset.
  assert.equal(offsetForRf(7_030_600, (hz) => 7_030_000 + hz), 600)
  assert.equal(offsetForRf(7_029_400, (hz) => 7_030_000 - hz), 600)
  assert.equal(offsetForRf(1, () => 5), null)
})
