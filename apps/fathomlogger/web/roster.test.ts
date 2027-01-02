import assert from "node:assert/strict"
import { test } from "node:test"

import { forScript, NO_SCRIPT, rosterFor } from "./roster.ts"
import type { RosterRow } from "./rules.ts"

const row = (over: Partial<RosterRow> = {}): RosterRow => ({
  call: "K1ABC", freqHz: 14_025_000, mhz: "14.025", band: "20M", mode: "CW", sources: ["cluster"], reporter: "N0CALL",
  comment: "CQ", heardMs: 0, dupe: false, needs: [], activations: [], watched: [], ...over,
})

test("the script gets every station by call, with the reason for the alert", () => {
  const rows = [row({ needs: ["new grid"], watched: ["Friend"] }), row({ band: "40M" }), row({ call: "__proto__", band: null })]
  const list = JSON.parse(JSON.stringify(rosterFor(rows, [{ call: "K1ABC", band: "20M", mode: "CW", kind: "ever", why: "new grid" }], new Date(0))))
  assert.deepEqual([list.format, list.version, list.at, list.alerted, list.test], ["fathomlogger-roster", 1, "1970-01-01T00:00:00.000Z", ["K1ABC"], false])
  assert.deepEqual(Object.keys(list.stations), ["K1ABC", "__proto__"])
  const [here, other] = list.stations.K1ABC
  assert.deepEqual([here.wanted, here.needs, here.watches, here.alert], [true, ["new grid"], ["Friend"], { kind: "ever", why: "new grid" }])
  assert.deepEqual([other.wanted, other.alert], [false, null])
})

test("each feed has its own say, and an off script gets nothing", () => {
  const due = [{ sources: ["cluster"] }, { sources: ["suite"] }, { sources: ["suite", "cluster"] }]
  const on = { ...NO_SCRIPT, path: "/hook", on: true }
  assert.equal(forScript(due, on).length, 3)
  assert.equal(forScript(due, { ...on, cluster: false }).length, 2)
  assert.equal(forScript(due, { ...on, cluster: false, suite: false }).length, 0)
  assert.equal(forScript(due, { ...on, on: false }).length, 0)
  assert.equal(forScript(due, NO_SCRIPT).length, 0)
})
