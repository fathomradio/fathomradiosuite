import assert from "node:assert/strict"
import { test } from "node:test"

import type { SpotRow } from "./bus.ts"
import { audioRange, addIgnore, heardBy, applyRules, callsCq, ignoreChoices, NO_RULES, ownFor, ownHunts, readRules, saveRules, watchMatches, watchProblem, type Rules, type Watch, living } from "./rules.ts"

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
  const rules: Rules = { hunt: { scope: "band", confirmed: true, kinds: ["pota"] }, only: ["cq"], lotwDays: 90, closing: true, from: "other", watch: [watch({ until: TODAY })], ignore: [{ field: "zone", text: "5" }], hideOwn: true, hideBeacons: true, hideContest: true, trust: "likely", minutes: 5, minDb: -20, maxDt: 1, audio: [300, 2700], own: [] }
  saveRules(store, rules)
  assert.deepEqual(readRules(store), rules)
  saved = JSON.stringify({ hunt: { scope: "moon", kinds: ["dxcc", "x"] }, only: ["cq", "moon"], from: "moon", watch: [watch({ how: "pattern", text: "(" }), null, watch({})], ignore: [{ field: "size", text: "1" }, 7], minutes: 7 })
  assert.deepEqual(readRules(store), { hunt: { scope: "log", confirmed: false, kinds: ["dxcc"] }, only: ["cq"], lotwDays: 0, closing: false, from: "", watch: [watch({})], ignore: [], hideOwn: false, hideBeacons: false, hideContest: false, trust: "", minutes: 30, minDb: null, maxDt: 0, audio: null, own: [] })
  saved = "not json"
  assert.deepEqual(readRules(store), NO_RULES)
})

test("one click ignores what a spot shows, once", () => {
  const choices = ignoreChoices(spot())
  assert.deepEqual(choices.map((i) => `${i.field} ${i.text}`), ["call K1ABC", "entity United States", "zone 5", "grid FN31", "spotter W1AMXY"])
  const once = addIgnore(NO_RULES, choices[0])
  assert.equal(addIgnore(once, { field: "call", text: "k1abc" }), once)
})

test("own spots, beacons and old spots can go", () => {
  const spots = [spot({ heardMs: 600_000 }), spot({ call: "N0CALL/P", heardMs: 600_000 }), spot({ call: "K1ABD/B", heardMs: 600_000 }), spot({ call: "W1AMXT", comment: "Beacon", heardMs: 600_000 })]
  const show = (over: Partial<Rules>, now = 600_000, working = "") => {
    const { rows, hidden } = applyRules({ ...NO_RULES, ...over }, spots, working, TODAY, "N0CALL", now)
    return [rows.map((r) => r.call).join(" "), hidden]
  }
  assert.deepEqual(show({}), ["K1ABC N0CALL/P K1ABD/B W1AMXT", 0])
  assert.deepEqual(show({ hideOwn: true, hideBeacons: true }), ["K1ABC", 3])
  assert.deepEqual(show({ hideBeacons: true, watch: [watch({ text: "W1AMXT" })] }), ["K1ABC N0CALL/P W1AMXT", 1])
  // An old spot is not counted as ignored.
  assert.deepEqual(show({ minutes: 5 }, 900_000), ["K1ABC N0CALL/P K1ABD/B W1AMXT", 0])
  assert.deepEqual(show({ minutes: 5 }, 900_001), ["", 0])
  assert.deepEqual(applyRules(NO_RULES, spots, "", TODAY, "N0CALL").rows.map((r) => r.mine ?? false), [false, true, false, false])
})

test("a spotter's region can be ignored", () => {
  const far = spot({ call: "K1ABD", reporterContinent: "EU", reporterZone: 14 })
  const left = (ignore: Rules["ignore"]) => applyRules({ ...NO_RULES, ignore }, [spot(), far], "", TODAY).rows.map((r) => r.call)
  assert.deepEqual(left([{ field: "spotterContinent", text: "eu" }]), ["K1ABC"])
  assert.deepEqual(left([{ field: "spotterZone", text: "14" }]), ["K1ABC"])
  assert.deepEqual(ignoreChoices(far).slice(-2).map((i) => i.text), ["EU", "14"])
})

test("a general CQ is told from a contest and from a zone", () => {
  for (const comment of ["CQ", "20 dB 22 WPM CQ", "cq dx", "CQ POTA US-9998"]) assert.equal(callsCq(comment), true, comment)
  for (const comment of ["", "CQ TEST", "cq ww", "CQ zone 5", "CQ 14", "CQZ 5", "tnx"]) assert.equal(callsCq(comment), false, comment)
})

test("only what the operator asks for is shown, with watched stations and new activations", () => {
  const plain = (over: Partial<SpotRow>) => spot({ activations: [], comment: "CQ", known: false, ...over })
  const show = (over: Partial<Rules>, s: SpotRow, working = "") => applyRules({ ...NO_RULES, ...over }, [s], working, TODAY).rows.length === 1
  assert.equal(show({ only: ["cq", "call", "grid"] }, plain({})), true)
  assert.equal(show({ only: ["cq"] }, plain({ comment: "tnx" })), false)
  assert.equal(show({ only: ["cq", "call"] }, plain({ known: true })), false)
  assert.equal(show({ only: ["grid"] }, plain({ grid: null })), false)
  assert.equal(show({ only: ["grid"] }, plain({ grid: null }), "K1ABC"), true)
  assert.equal(show({ only: ["grid"], watch: [watch({})] }, plain({ grid: null })), true)
  assert.equal(show({ only: ["grid", "cq"] }, spot({ grid: null })), true, "a park never worked")
})

test("closing messages, contests, directed CQs and the own entity", () => {
  const plain = (over: Partial<SpotRow>) => spot({ activations: [], comment: "CQ", known: false, ...over })
  const show = (over: Partial<Rules>, s: SpotRow, ownEntity = "Canada") => applyRules({ ...NO_RULES, ...over }, [s], "", TODAY, "", 0, ownEntity).rows.length === 1
  assert.equal(show({ only: ["cq"], closing: true }, plain({ comment: "RR73" })), true)
  assert.equal(show({ only: ["cq"] }, plain({ comment: "RR73" })), false)
  assert.equal(show({ only: ["cq"], closing: true }, plain({ comment: "5735" })), false)
  assert.equal(show({ hideContest: true }, plain({ comment: "CQ TEST" })), false)
  assert.equal(show({ hideContest: true }, plain({ comment: "latest CQ" })), true)
  const dx: Partial<Rules> = { ignore: [{ field: "cq", text: "dx" }] }
  assert.deepEqual([show(dx, plain({ comment: "CQ DX up" })), show(dx, plain({ comment: "CQ" })), show(dx, plain({ comment: "nice DX" }))], [false, true, true])
  const from = (f: Rules["from"], entity: string | null, own?: string) => show({ from: f }, plain({ entity }), own)
  assert.deepEqual([from("other", "Canada"), from("other", "Italy"), from("other", null), from("other", "Canada", "")], [false, true, false, true])
  assert.deepEqual([from("same", "canada"), from("same", "Italy")], [true, false])
  assert.equal(show({ from: "same" }, spot({ entity: "Italy" })), true, "a park never worked")
})

test("some spots follow rules of their own", () => {
  const { own: _, ...usual } = NO_RULES
  const rules: Rules = { ...NO_RULES, own: [
    { band: "40M", feed: "cluster", modes: [], rules: { ...usual, only: ["grid"], hunt: { ...usual.hunt, scope: "band" } } },
    { band: "", feed: "", modes: ["CW", "Phone"], rules: { ...usual, hideBeacons: true } },
  ] }
  const at = (over: Partial<SpotRow>) => ownFor(rules, spot(over))
  assert.equal(at({ band: "40M", sources: ["suite", "cluster"] }), 0)
  assert.equal(at({ band: "40M", sources: ["suite"], mode: "SSB" }), 1)
  assert.equal(at({ band: "20M", mode: "FT8" }), -1)
  const shown = (over: Partial<SpotRow>) => applyRules(rules, [spot({ activations: [], grid: null, ...over })], "", TODAY).rows.length
  assert.deepEqual([shown({ band: "40M", sources: ["cluster"] }), shown({ band: "40M", sources: ["suite"] }), shown({ call: "K1ABC/B" }), shown({ call: "K1ABC/B", mode: "FT8" })], [0, 1, 0, 1])
  assert.deepEqual(ownHunts(rules).map(({ hunt, ...scope }) => [scope, hunt.scope]), [[{ band: "40M", feed: "cluster", modes: [] }, "band"], [{ band: null, feed: null, modes: ["cw", "phone"] }, "log"]])
  let saved = JSON.stringify(rules)
  const store = { getItem: () => saved }
  assert.deepEqual(readRules(store), rules)
  saved = JSON.stringify({ own: [{ band: "9M", rules: {} }, { feed: "cluster" }, null, rules.own[0], rules.own[0], { modes: ["CW"], rules: { minutes: 7 } }] })
  assert.deepEqual(readRules(store).own.map((o) => [o.band, o.modes, o.rules.minutes]), [["40M", [], 30], ["", ["CW"], 30]])
})

test("stations that heard the operator are told by band, from reports and spots", () => {
  const own = (over: Partial<SpotRow>) => spot({ call: "N0CALL", heardMs: 5_000_000, ...over })
  const heard = heardBy("N0CALL", [["K1ABC", "20M"]], [own({ reporter: "K1ABD-#", band: "20M" }), own({ reporter: "W1AMXT", band: "20M", heardMs: 1 }), own({ call: "W1AMXY", reporter: "K1AMXT", band: "20M" })], 5_000_000)
  assert.deepEqual([...heard].sort(), ["K1ABC 20M", "K1ABD 20M"])
  assert.equal(heardBy("", [], [own({})], 0).size, 0)
  const show = (over: Partial<Rules>) => applyRules({ ...NO_RULES, ...over }, [{ band: "20M" }, { band: "40M" }, { call: "W1AMXT", band: "20M" }].map((o) => spot({ ...o, activations: [] })), "", TODAY, "N0CALL", 0, "", undefined, heard).rows.map((r) => `${r.call} ${r.band} ${r.heardMe ?? false}`)
  assert.deepEqual(show({}), ["K1ABC 20M true", "K1ABC 40M false", "W1AMXT 20M false"])
  assert.deepEqual(show({ only: ["heardme"] }), ["K1ABC 20M true"])
})

test("the list can keep to stations that confirm", () => {
  const now = Date.UTC(2026, 11, 17)
  const on = (call: string, lotw: string | null, eqsl = false, oqrs = false) => spot({ call, activations: [], heardMs: now, member: { lotw, eqsl, oqrs, clublog: null } })
  const spots = [on("K1ABC", "2026-12-01"), on("K1ABD", "2020-01-01", true), on("W1AMXT", null, false, true), spot({ call: "W1AMXY", activations: [], heardMs: now })]
  const left = (over: Partial<Rules>) => applyRules({ ...NO_RULES, ...over }, spots, "", TODAY, "", now).rows.map((r) => r.call).join(" ")
  assert.equal(left({ only: ["lotw"] }), "K1ABC K1ABD")
  assert.equal(left({ only: ["lotw"], lotwDays: 90 }), "K1ABC")
  assert.equal(left({ only: ["eqsl"] }), "K1ABD")
  assert.equal(left({ only: ["oqrs"] }), "W1AMXT")
})

test("limits hold for decodes, and an exchange is never hidden", () => {
  const now = Date.UTC(2026, 11, 17)
  const heard = (call: string, snr: number, dtMs: number, audioHz: number, over: Partial<SpotRow> = {}) => spot({
    call, activations: [], heardMs: now, comment: `CQ DX ${call} FN31`, entity: "Example",
    decode: { id: call, utcMs: now, program: "one", message: `CQ DX ${call} FN31`, mode: "FT8", freqHz: 14_075_000, band: "20M", audioHz, snr, dtMs, call, to: "", grid: "FN31", powerDbm: null, doubtful: false, playback: false }, ...over,
  })
  const spots = [heard("K1ABC", -5, 100, 1000), heard("K1ABD", -20, 100, 1000), heard("W1AMXT", -5, -1800, 1000), heard("W1AMXY", -5, 100, 2900), spot({ call: "K1AMXT", activations: [], heardMs: now, comment: "" })]
  const left = (over: Partial<Rules>, from = spots) => applyRules({ ...NO_RULES, ...over }, from, "", TODAY, "", now).rows.map((r) => r.call).join(" ")
  assert.equal(left({ minDb: -10 }), "K1ABC W1AMXT W1AMXY K1AMXT")
  assert.equal(left({ maxDt: 1 }), "K1ABC K1ABD W1AMXY K1AMXT")
  assert.equal(left({ audio: [200, 2700] }), "K1ABC K1ABD W1AMXT K1AMXT")
  assert.equal(left({ ignore: [{ field: "cqFrom", text: "Example" }] }), "K1AMXT")
  assert.equal(left({ minDb: 0 }, [heard("K1ABC", -5, 0, 1000, { exchange: "calling you" })]), "K1ABC")
  assert.equal(watchMatches({ name: "", field: "to", how: "is", text: "n0call", until: "", on: true }, { ...spots[0], decode: { ...spots[0].decode!, to: "N0CALL" } }, TODAY), true)
  assert.deepEqual([audioRange([200, 2700]), audioRange([2700, 200]), audioRange([0, 9000]), audioRange("x")], [[200, 2700], null, null, null])
})

test("a spot needs the support asked for, unless it is watched", () => {
  const rows = [spot({ call: "K1ABD", trust: "doubtful" }), spot({ call: "W1AMXT", trust: "single" }), spot({ call: "K1AMXT", trust: "sure" }), spot({ call: "K1AMXR" })]
  const calls = (over: Partial<Rules>) => applyRules({ ...NO_RULES, ...over }, rows, "", TODAY).rows.map((r) => r.call).join(" ")
  assert.equal(calls({}), "K1ABD W1AMXT K1AMXT K1AMXR")
  assert.equal(calls({ trust: "single" }), "W1AMXT K1AMXT K1AMXR")
  assert.equal(calls({ trust: "likely" }), "K1AMXT K1AMXR")
  assert.equal(calls({ trust: "sure", watch: [watch({ text: "K1ABD" })] }), "K1ABD K1AMXT K1AMXR")
})

test("each source of a spot stays for the minutes of its own feed", () => {
  const min = 60_000
  const both = spot({ sources: ["cluster", "pota"], ages: { cluster: 0, pota: 10 * min }, heardMs: 10 * min })
  const rules: Rules = { ...NO_RULES, minutes: 5, own: [{ band: "", feed: "cluster", modes: [], rules: { ...NO_RULES, minutes: 15 } }] }
  const at = (minutes: number) => living(rules, both, minutes * min)?.sources
  assert.deepEqual(at(12), ["cluster", "pota"])
  assert.deepEqual(at(15), ["cluster", "pota"])
  assert.equal(at(16), undefined)
  // With the longer time for the park site, the cluster goes first.
  const other: Rules = { ...rules, minutes: 30, own: [{ ...rules.own[0], rules: { ...NO_RULES, minutes: 5 } }] }
  assert.deepEqual(living(other, both, 6 * min)?.sources, ["pota"])
})
