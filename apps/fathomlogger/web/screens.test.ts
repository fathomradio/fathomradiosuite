import assert from "node:assert/strict"
import { test } from "node:test"

import type { ScreensView } from "./api.ts"
import type { RosterRow } from "./rules.ts"
import { readScreens, saveScreens, screenLines, screensLine, standAlone, wantsMap } from "./screens.ts"

const spot = (over: Partial<RosterRow> = {}): RosterRow => ({
  call: "K1ABC", freqHz: 14_025_000, mhz: "14.025", band: "20m", mode: "CW", sources: [], reporter: "N0CALL", comment: "", heardMs: 1000.4,
  dupe: false, needs: [], activations: [], watched: [], ...over,
})

const view = (screens: ScreensView["screens"], problem: string | null = null): ScreensView => ({ address: "http://127.0.0.1:7340/", fingerprint: null, problem, invitation: null, asking: [], screens })

test("it is off until turned on, and damage turns it off", () => {
  const saved = new Map<string, string>()
  const store = { getItem: (k: string) => saved.get(k) ?? null, setItem: (k: string, v: string) => void saved.set(k, v) }
  assert.deepEqual(readScreens(store), { on: false, address: "", view: null })
  saveScreens(store, { on: true, address: "127.0.0.1:7340", view: 2 })
  assert.deepEqual(readScreens(store), { on: true, address: "127.0.0.1:7340", view: 2 })
  for (const bad of ["{", "3", '{"on":1,"view":9,"address":4}']) {
    saved.set("fathomlogger.screens", bad)
    assert.deepEqual(readScreens(store), { on: false, address: "", view: null })
  }
})

test("a line says where the station is and why it matters", () => {
  const park = { program: "POTA", reference: "US-0001" } as RosterRow["activations"][number]
  const [a, b, c] = screenLines([
    spot({ activations: [park], entity: "United States", watched: ["Friend"], needs: ["new grid"], heardMe: true }),
    spot({ entity: "Canada", dupe: true }),
    spot({ grid: "FN31" }),
  ], (s) => (s.needs.length ? "new grid" : null))
  assert.deepEqual([a!.place, a!.why, a!.heardMs], ["US-0001", "new grid, Heard you, Friend", 1000])
  assert.deepEqual([b!.place, b!.why], ["Canada", "Worked before"])
  assert.deepEqual([c!.place, c!.why], ["FN31", ""])
  assert.equal(screenLines(Array.from({ length: 200 }, () => spot()), () => null).length, 60)
})

test("the map is drawn only for a screen that watches it", () => {
  const screen = { id: "1", name: "TV", show: "map", here: true } as const
  assert.equal(wantsMap(null), false)
  assert.equal(wantsMap(view([{ ...screen, here: false }, { ...screen, show: "spots" }])), false)
  assert.equal(wantsMap(view([screen])), true)
  assert.equal(screensLine(view([screen, { ...screen, here: false }])), "On, 1 screen is watching")
  assert.equal(screensLine(view([], "gone")), "gone")
})

test("the picture needs nothing around it", () => {
  const svg = standAlone('<svg xmlns="http://www.w3.org/2000/svg" viewBox="-5 -5 10 10" class="h-auto" style="touch-action: none"><path stroke="var(--color-line)" fill="var(--color-none, red)"/></svg>')
  assert.equal(svg, '<svg xmlns="http://www.w3.org/2000/svg" viewBox="-5 -5 10 10" color="#7dffe1" font-family="sans-serif"><path stroke="#2c3b4a" fill="#e8edf2"/></svg>')
})
