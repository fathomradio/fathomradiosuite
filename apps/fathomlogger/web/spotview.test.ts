import assert from "node:assert/strict"
import { test } from "node:test"

import { parseLocator } from "@fathom/map/geo"
import { addWatch, NO_RULES, type RosterRow } from "./rules.ts"
import { choiceOf, EVERY_SPOT, onRadio, readView, spotActions, USUAL_VIEW, withChoice } from "./spotview.ts"

const spot: RosterRow = {
  call: "K1ABC", freqHz: 14_025_000, mhz: "14.025", band: "20M", mode: "CW", sources: ["cluster"], reporter: "W1AMXY-#",
  comment: "CQ DX", heardMs: 0, dupe: false, needs: [], watched: [], entity: "United States", dxcc: 291, cqZone: 5, grid: "FN31pr",
  activations: [{ program: "POTA", reference: "US-9998", name: null, status: "new" }],
}
const home = parseLocator("EN91")!.center
const labels = (cell: Parameters<typeof spotActions>[1], s = spot, at: typeof home | null = home) => spotActions(s, cell, at).map((a) => a.label)

test("the view is kept, an earlier band map stays one, and nonsense is the usual", () => {
  const store = (all: Record<string, string>) => ({ getItem: (k: string) => all[k] ?? null })
  assert.deepEqual(readView(store({})), USUAL_VIEW)
  assert.equal(readView(store({ "fathomlogger.spots.view": "band" })).look, "band")
  assert.deepEqual(readView(store({ "fathomlogger.spots.look": '{"look":"x","controls":false,"onTop":1,"entity":"flag"}' })), { ...USUAL_VIEW, controls: false, entity: "flag" })
  assert.deepEqual(readView(store({ "fathomlogger.spots.look": "{" })), USUAL_VIEW)
})

test("each band keeps its own choices only when asked", () => {
  const all = withChoice(withChoice({}, true, "20M", { mode: "CW" }), true, "40M", { show: "needed" })
  assert.deepEqual(choiceOf(all, true, "20M"), { ...EVERY_SPOT, mode: "CW" })
  assert.deepEqual(choiceOf(all, true, "40M"), { ...EVERY_SPOT, show: "needed" })
  assert.deepEqual(choiceOf(all, false, "20M"), EVERY_SPOT)
  assert.equal(choiceOf(withChoice({}, false, "20M", { mode: "CW" }), false, "40M").mode, "CW")
})

test("a spot is tuned only by a live reading near it", () => {
  const rig = { freqHz: 14_025_400, mode: "CW", stale: false }
  assert.ok(onRadio(spot, rig))
  assert.ok(!onRadio(spot, { ...rig, stale: true }))
  assert.ok(!onRadio(spot, { ...rig, freqHz: 14_026_000 }))
  assert.ok(onRadio({ ...spot, mode: "SSB" }, { ...rig, freqHz: 14_026_000 }))
  assert.ok(!onRadio(spot, null))
})

test("the actions suit the cell", () => {
  assert.ok(labels("call").includes("Ignore K1ABC"))
  assert.ok(labels("entity").includes("Point out United States in the list"))
  assert.ok(labels("refs").includes("Watch for US-9998"))
  assert.ok(labels("spotter").includes("Watch for W1AMXY"), "a skimmer by its plain call")
  assert.ok(labels("spotter").includes("Look up W1AMXY"))
  assert.ok(spotActions(spot, "call", null, ["WSJT-X"]).some((a) => a.kind === "fill" && a.label === "Fill in at WSJT-X"))
  assert.ok(spotActions(spot, "refs", null, [], [{ id: null, name: "Lead tent" }]).some((a) => a.kind === "pass" && a.label === "Pass to Lead tent"))
  assert.ok(labels("zone").includes("Contacts with CQ zone 5"))
  assert.deepEqual(labels("itu"), labels("call"), "nothing there falls back to the call")
  // Each starts the same way, so drafting and tuning never move.
  for (const cell of ["call", "grid", "refs", "comment"] as const) assert.match(labels(cell).slice(0, 2).join(), /^Draft.*Tune/)
})

test("the antenna is offered only with a grid on both ends", () => {
  const aims = spotActions(spot, "call", home).flatMap((a) => (a.kind === "aim" ? [a] : []))
  assert.equal(aims.length, 2)
  assert.equal((aims[0].azimuth + 180) % 360, aims[1].azimuth)
  assert.ok(aims.every((a) => a.azimuth >= 0 && a.azimuth < 360))
  assert.ok(!labels("call", spot, null).some((l) => l.startsWith("Point the")))
  assert.ok(!labels("call", { ...spot, grid: null, logGrid: "FN31" }).some((l) => l.startsWith("Point the")))
})

test("the same watch is added once", () => {
  const once = addWatch(NO_RULES, "call", "K1ABC")
  assert.equal(once.watch.length, 1)
  assert.equal(addWatch(once, "call", "k1abc"), once)
})
