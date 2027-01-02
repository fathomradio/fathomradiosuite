import { test } from "node:test"
import assert from "node:assert/strict"
import { BANDS } from "./src/bands.ts"
import { PLAN_REGIONS, bandPlanFor, cwSegment, inCwSegment, planMarksIn } from "./src/bandplan.ts"
import { DEFAULT_PREFS, readPrefs, writePrefs } from "./src/prefs.ts"

const cwEnds = (region: Parameters<typeof bandPlanFor>[0]) =>
  bandPlanFor(region)
    .filter((mark) => mark.kind === "cw-end")
    .map((mark) => mark.khz)

test("each region ends the CW segment where its own band plan does", () => {
  assert.ok(cwEnds("r1").includes(1_838))
  assert.ok(cwEnds("r2").includes(1_839))
  assert.ok(cwEnds("r3").includes(1_830))
  assert.ok(cwEnds("r3").includes(3_535) && cwEnds("r3").includes(7_030))
  for (const region of ["r1", "r2"] as const) assert.ok(cwEnds(region).includes(3_570) && cwEnds(region).includes(7_040))
  assert.deepEqual(
    planMarksIn(7_000, 7_100, false, "r3").map((m) => `${m.label}@${m.khz}`),
    ["edge@7000", "CW end@7030", "QRP@7030", "FT8@7074"],
  )
})

test("contest runs CW up to the FT8 frequency and draws one line there", () => {
  assert.deepEqual(cwSegment(14_030, "contest"), { lowKhz: 14_000, highKhz: 14_074 })
  assert.ok(inCwSegment(14_072, "contest"))
  assert.ok(!inCwSegment(14_072, "r1"))
  const at = planMarksIn(14_070, 14_080, false, "contest")
  assert.deepEqual(at.map((m) => m.label), ["FT8"])
  // No contests on the WARC bands: they keep the IARU end.
  assert.ok(!inCwSegment(18_097, "contest"))
})

test("decode-only-CW keeps the CW segment and drops FT8, RTTY and phone", () => {
  for (const { id } of PLAN_REGIONS) {
    assert.ok(inCwSegment(14_025, id), id)
    assert.ok(!inCwSegment(14_074.5, id), `${id} FT8`)
    assert.ok(!inCwSegment(14_200, id), `${id} phone`)
    assert.ok(inCwSegment(1_825, id), `${id} 160`)
    assert.ok(!inCwSegment(1_840.5, id), `${id} 160 FT8`)
    assert.ok(inCwSegment(50_090, id), `${id} 6 m`)
  }
  assert.ok(inCwSegment(3_560, "r2"))
  assert.ok(!inCwSegment(3_560, "r3"), "Region 3 ends 80 m CW at 3535")
})

test("60 m, 2 m and frequencies outside the bands are never dropped", () => {
  for (const { id } of PLAN_REGIONS) {
    assert.ok(inCwSegment(5_354, id))
    assert.ok(inCwSegment(144_300, id))
    assert.ok(inCwSegment(13_500, id), "between bands (transverter or a wrong dial)")
    assert.ok(inCwSegment(Number.NaN, id))
  }
})

test("every CW end sits inside its band", () => {
  for (const { id } of PLAN_REGIONS) {
    for (const khz of cwEnds(id)) assert.ok(BANDS.some((b) => khz > b.lowKhz && khz < b.highKhz), `${id} ${khz}`)
  }
})

test("region and CW-only survive a save, junk falls back", () => {
  const prefs = readPrefs(writePrefs({ ...DEFAULT_PREFS, planRegion: "r3", cwOnly: true }))
  assert.equal(prefs.planRegion, "r3")
  assert.equal(prefs.cwOnly, true)
  assert.equal(readPrefs('{"planRegion":"r9","cwOnly":"yes"}').planRegion, DEFAULT_PREFS.planRegion)
  assert.equal(readPrefs("{}").cwOnly, false, "off unless turned on")
})
