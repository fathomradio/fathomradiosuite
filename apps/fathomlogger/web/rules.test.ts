import assert from "node:assert/strict"
import { test } from "node:test"

import type { SpotRow } from "./bus.ts"
import { addIgnore, applyRules, ignoreChoices, NO_RULES, readRules, saveRules, watchMatches, watchProblem, type Rules, type Watch } from "./rules.ts"

const spot = (over: Partial<SpotRow> = {}): SpotRow => ({
  call: "K1ABC", freqHz: 14_025_000, mhz: "14.025", band: "20M", mode: "CW", sources: ["cluster"], reporter: "W1AMXY-#",
  comment: "CQ test", heardMs: 1, dupe: false, needs: [], grid: "FN31AA", entity: "United States", continent: "NA", cqZone: 5,
  activations: [{ program: "POTA", reference: "US-9998", name: null, status: "new" }], ...over,
})
const watch = (over: Partial<Watch>): Watch => ({ name: "", field: "call", how: "is", text: "K1ABC", until: "", on: true, ...over })
const TODAY = "2026-12-22"

test("a watch matches exactly, in part or by pattern, until its last UTC day", () => {
  const hit = (over: Partial<Watch>, s = spot()) => watchMatches(watch(over), s, TODAY)
  assert.equal(hit({ text: " k1abc " }), true)
  assert.equal(hit({}, spot({ call: "K1ABC/P" })), false)
  assert.equal(hit({ how: "has" }, spot({ call: "K1ABC/P" })), true)
  assert.equal(hit({ how: "pattern", text: "^k1a[bm]" }), true)
  assert.equal(hit({ how: "pattern", text: "^1A" }), false)
  assert.equal(hit({ field: "reference", text: "us-9998" }), true)
  assert.equal(hit({ field: "grid", text: "FN31" }), true)
  assert.equal(hit({ field: "grid", text: "FN32" }), false)
  assert.equal(hit({ field: "spotter", text: "W1AMXY" }), true)
  assert.equal(hit({ field: "comment", how: "has", text: "test" }), true)
  assert.equal(hit({ on: false }), false)
  assert.equal(hit({ until: TODAY }), true)
  assert.equal(hit({ until: "2026-12-21" }), false)
})

test("a rule that cannot work is refused", () => {
  assert.match(watchProblem({ how: "is", text: " " })!, /Enter/)
  assert.match(watchProblem({ how: "pattern", text: "K1(" })!, /regular expression/)
  assert.equal(watchProblem({ how: "has", text: "K1(" }), null)
})

test("ignored stations go, except one that is watched or being worked", () => {
  const show = (rules: Partial<Rules>, working = "") => {
    const { rows, hidden } = applyRules({ ...NO_RULES, ...rules }, [spot(), spot({ call: "VE3/N0CALL", entity: "Canada", cqZone: 4, grid: null, reporter: "K1ABD" })], working, TODAY)
    return [rows.map((r) => r.call).join(" "), hidden]
  }
  assert.deepEqual(show({}), ["K1ABC VE3/N0CALL", 0])
  assert.deepEqual(show({ ignore: [{ field: "entity", text: "canada" }] }), ["K1ABC", 1])
  assert.deepEqual(show({ ignore: [{ field: "zone", text: "5" }] }), ["VE3/N0CALL", 1])
  assert.deepEqual(show({ ignore: [{ field: "spotter", text: "W1AMXY" }] }), ["VE3/N0CALL", 1])
  assert.deepEqual(show({ ignore: [{ field: "grid", text: "FN31" }] }), ["VE3/N0CALL", 1])
  const byEntity = [{ field: "entity" as const, text: "United States" }]
  assert.deepEqual(show({ ignore: byEntity, watch: [watch({})] }), ["K1ABC VE3/N0CALL", 0])
  assert.deepEqual(show({ ignore: [{ field: "call", text: "K1ABC" }], watch: [watch({})] }), ["VE3/N0CALL", 1])
  assert.deepEqual(show({ ignore: [{ field: "call", text: "K1ABC" }] }, "k1abc"), ["K1ABC VE3/N0CALL", 0])
})

test("each match is explained by the watch's name", () => {
  const { rows } = applyRules({ ...NO_RULES, watch: [watch({ name: "Friend" }), watch({ field: "grid", text: "FN31" })] }, [spot()], "", TODAY)
  assert.deepEqual(rows[0].watched, ["Friend", "FN31"])
})

test("rules survive a restart, and a damaged one is left out alone", () => {
  let saved = ""
  const store = { getItem: () => saved, setItem: (_: string, value: string) => { saved = value } }
  const rules: Rules = { hunt: { scope: "band", confirmed: true, kinds: ["pota"] }, watch: [watch({ until: TODAY })], ignore: [{ field: "zone", text: "5" }] }
  saveRules(store, rules)
  assert.deepEqual(readRules(store), rules)
  saved = JSON.stringify({ hunt: { scope: "moon", kinds: ["dxcc", "x"] }, watch: [watch({ how: "pattern", text: "(" }), null, watch({})], ignore: [{ field: "size", text: "1" }, 7] })
  assert.deepEqual(readRules(store), { hunt: { scope: "log", confirmed: false, kinds: ["dxcc"] }, watch: [watch({})], ignore: [] })
  saved = "not json"
  assert.deepEqual(readRules(store), NO_RULES)
})

test("one click ignores what a spot shows, once", () => {
  const choices = ignoreChoices(spot())
  assert.deepEqual(choices.map((i) => `${i.field} ${i.text}`), ["call K1ABC", "entity United States", "zone 5", "grid FN31", "spotter W1AMXY"])
  const once = addIgnore(NO_RULES, choices[0])
  assert.equal(addIgnore(once, { field: "call", text: "k1abc" }), once)
})
