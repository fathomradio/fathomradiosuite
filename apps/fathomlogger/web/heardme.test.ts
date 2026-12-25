import assert from "node:assert/strict"
import { test } from "node:test"

import type { HeardWhere } from "./api.ts"
import { FROM_NETWORK, heardHeat, heardMarks, heardText, readHeard, saveHeard } from "./heardme.ts"

const one = (reporter: string, grid: string, band = "20M", db: number | null = -12, atMs = 5): HeardWhere => ({ reporter, grid, db, freqHz: 14_075_000, band, mode: "FT8", atMs })
const all = [one("K1ABD", "FN31"), one("K1ABD", "FN31", "40M", null), one("W1AMXT", "FN42"), one("W1AMXY", "IO91"), one("K1ABD", "FN31", "20M", -20, 1)]

test("each station is one mark on a band, with its newest report", () => {
  const marks = heardMarks(all)
  assert.deepEqual(marks.map((m) => [m.label, m.source]), [["K1ABD", `PSK Reporter, -12 dB, 20M, FT8, ${FROM_NETWORK}`], ["K1ABD", `PSK Reporter, 40M, FT8, ${FROM_NETWORK}`], ["W1AMXT", `PSK Reporter, -12 dB, 20M, FT8, ${FROM_NETWORK}`], ["W1AMXY", `PSK Reporter, -12 dB, 20M, FT8, ${FROM_NETWORK}`]])
  assert.equal(heardMarks(all.filter((h) => h.band === "40M")).length, 1)
})

test("squares are stronger with more reports", () => {
  const heat = heardHeat(all)
  assert.deepEqual(heat.map((h) => h.title).sort(), ["Heard you here: 1 report from 1 station", "Heard you here: 4 reports from 2 stations"])
  const [busy, quiet] = [heat.find((h) => h.title.includes("4 "))!, heat.find((h) => h.title.includes("1 report "))!]
  assert.ok(busy.opacity > quiet.opacity && quiet.opacity >= 0.2 && busy.opacity <= 0.7)
  assert.equal(heardHeat([one("K1ABD", "nowhere")]).length, 0)
})

test("the line says how many and since when", () => {
  const choice = { show: "heat" as const, minutes: 60, band: "", other: false, alone: false }
  assert.equal(heardText(all, choice), "Heard you in the last hour: 5 reports from 3 stations")
  assert.match(heardText([], { ...choice, minutes: 360, band: "40M" }), /^Nobody is known to have heard you on 40M in the last 6 hours/)
})

test("it is off until asked for", () => {
  let kept: string | null = null
  const store = { getItem: () => kept, setItem: (_: string, v: string) => { kept = v } }
  const off = { show: "", minutes: 60, band: "", other: false, alone: false }
  assert.deepEqual(readHeard(store), off)
  const kinds = { show: "heat", minutes: 360, band: "20M", other: true, alone: true } as const
  saveHeard(kinds, store)
  assert.deepEqual(readHeard(store), kinds)
  for (kept of ["{", "[]", '{"show":"all","minutes":7}']) assert.deepEqual(readHeard(store), off)
})
