import assert from "node:assert/strict"
import test from "node:test"

import { heardFirst, judged, nextBest, PASS_MS, passKey } from "./rank.ts"
import type { RosterRow } from "./rules.ts"

const NOW = Date.parse("2026-12-22T12:00:00Z")
const MIN = 60_000
const row = (call: string, over: Partial<RosterRow> = {}): RosterRow => ({
  call, freqHz: 14_025_000, mhz: "14.025", band: "20M", mode: "CW", sources: ["cluster"], reporter: "W1AMXY", comment: "",
  heardMs: NOW - MIN, dupe: false, needs: ["new park"], watched: [], activations: [], ...over,
})
const HERE = { continent: "NA", cqZone: 5 }
const look = (rows: RosterRow[]) => judged(rows, rows, HERE, "N0CALL", NOW)
const one = (s: RosterRow, ...others: RosterRow[]) => look([s, ...others])[0].judged!
const decode = (to: string) => ({ id: to, utcMs: NOW - MIN, program: "WSJT-X", message: "", mode: "FT8", freqHz: 14_075_000, band: "20M", audioHz: 900, snr: -10, dtMs: 0, call: "", to, grid: "", powerDbm: null, doubtful: false, playback: false })

test("the chance to be heard comes from what this station hears and who heard it", () => {
  assert.equal(one(row("K1ABC")).chance, "unknown")
  assert.equal(one(row("K1ABC", { sources: ["suite"] })).chance, "good")
  assert.equal(one(row("K1ABC", { heardMe: true })).chance, "good")
  assert.equal(one(row("K1ABC", { reporterZone: 5 })).chance, "fair")
  assert.equal(one(row("K1ABC", { sources: ["suite"], movedTo: "14.03" })).chance, "poor")
  // An old report of the own receiver does not count.
  assert.equal(one(row("K1ABC", { sources: ["suite", "cluster"], ages: { suite: NOW - 20 * MIN, cluster: NOW } })).chance, "unknown")
  const others = ["K1ABD", "K1AMXT", "K1AMXR", "W1AMXY", "W1AMXT"].map((call) => row(call, { sources: ["suite"] }))
  const deaf = one(row("K1ABC"), ...others)
  assert.equal(deaf.chance, "poor")
  assert.ok(deaf.reasons.includes("your receiver hears others on 20M, but not this one"))
  assert.equal(one(row("K1ABC", { band: "40M" }), ...others).chance, "unknown", "another band")
})

test("callers are counted where a decoder reads them, and otherwise only guessed at", () => {
  const ft8 = (call: string, over: Partial<RosterRow> = {}) => row(call, { mode: "FT8", sources: ["suite"], ...over })
  const [busy, quiet] = look([ft8("K1ABC"), ft8("K1ABD"), ft8("K1AMXT", { decode: decode("K1ABC") }), ft8("K1AMXR", { decode: decode("K1ABC") }), ft8("N0CALL", { decode: decode("K1ABC") })])
  assert.deepEqual([busy.judged!.callers, quiet.judged!.callers], [2, 0], "the own calls are not others")
  assert.ok(quiet.judged!.rank > busy.judged!.rank)
  assert.equal(one(row("K1ABC")).callers, null)
  for (const over of [{ comment: "UP 2" }, { comment: "big pileup" }, { people: 3 }]) assert.equal(one(row("K1ABC", over)).busy, true, JSON.stringify(over))
  assert.equal(one(row("K1ABC", { comment: "loud" })).busy, false)
})

test("the next station is one the log needs, with a chance, until it is passed over", () => {
  const rows = look([
    row("K1ABC", { needs: ["new grid"] }),
    row("K1ABD", { needs: ["new entity"], sources: ["suite"] }),
    row("K1AMXT", { needs: ["new entity", "new zone"], movedTo: "14.03", trust: "doubtful" }),
    row("K1AMXR", { needs: [], sources: ["suite"], heardMe: true }),
    row("W1AMXT", { needs: ["new entity"], sources: ["suite"], dupe: true }),
  ])
  assert.equal(nextBest(rows, new Map(), NOW)?.call, "K1ABD")
  const passed = new Map([[passKey(rows[1]), NOW]])
  assert.equal(nextBest(rows, passed, NOW + 1)?.call, "K1ABC")
  assert.equal(nextBest(rows, passed, NOW + PASS_MS)?.call, "K1ABD")
  assert.equal(nextBest(rows, passed, NOW, "K1ABC"), null, "one is in work, one poor, one worked, one not needed")
  assert.equal(rows[4].judged!.rank, 0)
  const caller = look([row("K1ABD", { needs: ["new entity"], sources: ["suite"] }), row("K1AMXR", { needs: [], exchange: "calling you" })])
  assert.equal(nextBest(caller, new Map(), NOW)?.call, "K1AMXR", "who calls is answered first")
})

test("what this station hears comes first, each part in its order", () => {
  const rows = [row("K1ABC"), row("K1ABD", { sources: ["suite"] }), row("K1AMXT"), row("K1AMXR", { sources: ["suite", "rbn"] })]
  assert.deepEqual(heardFirst(rows, NOW).map((s) => s.call), ["K1ABD", "K1AMXR", "K1ABC", "K1AMXT"])
})
