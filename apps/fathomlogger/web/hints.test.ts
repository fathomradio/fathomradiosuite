import assert from "node:assert/strict"
import { test } from "node:test"

import { follow, hintsFor, newTrack, readMuted, saveMuted, type Track } from "./hints.ts"
import type { RosterRow } from "./rules.ts"

const MIN = 60_000
const T = Date.UTC(2026, 11, 23, 12)
const row = (call: string, band: string, heardMs: number, more: Partial<RosterRow> = {}): RosterRow => ({
  call, band, freqHz: 28_020_000, mhz: "28.02", mode: "CW", sources: ["suite"], reporter: "fathomcw", comment: "", heardMs, dupe: false, needs: [], activations: [], watched: [], ...more,
})
const text = (track: Track, now: number) => hintsFor([], track, null, [], now).map((h) => h.text)

test("a band opens when several stations follow a silence that was listened to", () => {
  const three = (at: number) => ["K1ABC", "K1ABD", "W1AMXT"].map((c) => row(c, "10m", at))
  let track = follow(newTrack(T), [], null, T)
  assert.deepEqual(text(follow(track, three(T + MIN), null, T + MIN), T + MIN), [], "just started")
  const now = T + 60 * MIN
  assert.deepEqual(text(follow(track, three(now), null, now), now), ["10M may be opening: your receiver heard 3 stations in the last 10 minutes, and none in the 30 before"])
  assert.deepEqual(text(follow(track, three(now).slice(1), null, now), now), [], "two are not enough")
  assert.deepEqual(text(follow(track, three(now).map((s) => ({ ...s, sources: ["cluster"] })), null, now), now), [], "heard elsewhere")
  // One station heard before, even when its row now shows a later time.
  track = follow(track, [row("K1ABC", "10m", now - 20 * MIN)], null, now - 20 * MIN)
  assert.deepEqual(text(follow(track, three(now), null, now), now), [])
  // The radio has only just been turned to the band, and has left it again.
  track = follow(follow(newTrack(T), [], "20m", T), [], "10m", now - 5 * MIN)
  track = follow(track, three(now), "20m", now)
  assert.deepEqual(text(track, now), [])
})

test("a near activation and a station from the log say why, and each kind can be muted", () => {
  const home = { lat: 41.7, lon: -72.7 }
  const at = (reference: string) => [{ program: "POTA", reference, status: "new" } as RosterRow["activations"][number]]
  const rows = [
    row("K1ABC", "20m", T - 2 * MIN, { grid: "FN31", activations: at("US-9999"), sources: ["pota"] }),
    row("W1AMXT", "20m", T, { grid: "DM79", activations: at("US-9998"), sources: ["pota"] }),
    row("K1ABD", "15m", T - MIN, { known: true }),
    row("W1AMXY", "15m", T, { known: true, dupe: true }),
  ]
  const track = newTrack(T)
  const all = hintsFor(rows, track, home, [], T)
  assert.deepEqual(all.map((h) => h.kind), ["nearby", "returning"])
  assert.match(all[0].text, /^K1ABC is at US-9999, \d+ km from you \(pota, 2 ?m/)
  assert.match(all[1].text, /^K1ABD is in your log, and your receiver hears it on 15M CW/)
  assert.deepEqual(hintsFor(rows, track, null, [], T).map((h) => h.kind), ["returning"], "no place of one's own")
  const kept = new Map<string, string>()
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) }
  saveMuted(store, ["returning"])
  assert.deepEqual(hintsFor(rows, track, home, readMuted(store), T).map((h) => h.kind), ["nearby"])
})
