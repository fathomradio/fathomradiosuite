import assert from "node:assert/strict"
import { test } from "node:test"

import { MOST, markersOf } from "./markers.ts"
import type { RosterRow } from "./rules.ts"

const row = (call: string, freqHz: number, over: Partial<RosterRow> = {}): RosterRow => ({
  call, freqHz, mhz: "", band: "20M", mode: "CW", sources: ["cluster"], reporter: "N0CALL",
  comment: "", heardMs: 1, dupe: false, needs: [], activations: [], watched: [], ...over,
})
const park = [{ program: "POTA" as const, reference: "US-9998", name: null, status: "new" as const }]

test("a marker says what the list says", () => {
  const [a, b, c, d] = markersOf([
    row("K1AMXT", 14_040_000, { dupe: true, needs: ["new grid"] }),
    row("K1ABD", 14_030_000, { needs: ["new grid on 20M"] }),
    row("K1ABC", 14_025_000, { needs: ["new park"], activations: park, sources: ["suite", "pota"] }),
    row("W1AMXY", 14_050_000, { watched: ["Friend"] }),
    row("N0CALL", 14_060_000, { mine: true }),
  ], null)
  assert.deepEqual(a, { call: "K1ABC", freq_hz: 14_025_000, mode: "CW", heard_ms: 1, sources: ["suite", "pota"], standing: "new", note: "new park, US-9998" })
  assert.deepEqual([b!.standing, c!.standing, d!.standing, d!.note], ["needed", "dupe", "", "watched: Friend"])
  assert.equal(markersOf([row("N0CALL", 14_060_000, { mine: true })], null).length, 0)
})

test("a long list keeps the ones near the dial, and no text is too long", () => {
  const many = Array.from({ length: 500 }, (_, n) => row("K1ABC", 14_000_000 + n * 1000, { needs: ["new\n".repeat(60)] }))
  const list = markersOf(many, 14_400_000)
  assert.equal(list.length, MOST)
  assert.ok(list[0]!.freq_hz >= 14_300_000 && list.every((m) => m.note!.length <= 80 && !/\p{Cc}/u.test(m.note!)))
})
