import assert from "node:assert/strict"
import test from "node:test"

import { alertFor, newAlerts, NO_ALERTS, type Fired } from "./alerts.ts"
import { needsEntity, reachOf, reachText, withReach } from "./reach.ts"
import type { RosterRow } from "./rules.ts"

const row = (over: Partial<RosterRow> = {}): RosterRow => ({
  call: "K1ABC", freqHz: 14_025_000, mhz: "14.025", band: "20M", mode: "CW", sources: ["cluster"], reporter: "N0CALL", dxcc: 291, entity: "United States",
  comment: "", heardMs: 1, dupe: false, needs: ["new entity on 20M"], activations: [], watched: [], ...over,
})
const heard = reachOf([[291, "20M", 2]])

test("a spot knows whether its country hears the operator on its band", () => {
  const reach = (over: Partial<RosterRow>) => withReach([row(over)], heard)[0]!.reach
  assert.equal(reach({}), 2)
  assert.equal(reach({ band: "40M" }), undefined)
  assert.equal(reach({ dxcc: 1 }), undefined)
  assert.equal(reach({ dxcc: null }), undefined)
  assert.equal(reachText(withReach([row()], heard)[0]!), "2 stations in United States heard you on 20M in the last hour")
})

test("a needed country alerts once more when it can be reached", () => {
  assert.equal(needsEntity(["new grid", "unconfirmed entity"]), "unconfirmed entity")
  assert.equal(needsEntity(["new grid", "new entity, perhaps"]), undefined)
  assert.equal(alertFor(withReach([row({ needs: ["new grid"] })], heard)[0]!, ["reach"]), null)
  assert.equal(alertFor(row(), ["reach"]), null)
  const fired: Fired = new Map()
  const settings = { ...NO_ALERTS, on: true, kinds: ["reach" as const, "needed" as const] }
  assert.deepEqual(newAlerts([row()], settings, fired, 0).map((a) => a.kind), ["needed"])
  const [again] = newAlerts(withReach([row()], heard), settings, fired, 60_000)
  assert.equal(again?.kind, "reach")
  assert.equal(again?.why, "new entity on 20M, 2 stations in United States heard you on 20M in the last hour")
  assert.deepEqual(newAlerts(withReach([row()], heard), settings, fired, 120_000), [])
})
