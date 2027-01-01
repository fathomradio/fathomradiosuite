import assert from "node:assert/strict"
import { test } from "node:test"

import type { ListKind, ListView, Profile } from "./api.ts"
import type { RigView } from "./bus.ts"
import { readiness, readyLine, type Here } from "./ready.ts"

const NOW = Date.UTC(2026, 11, 23)
const DAY = 86_400_000
const list = (kind: ListKind, days: number, rows = 1000) => ({ kind, rows, fetchedMs: NOW - days * DAY, fresh: false, busy: false, problem: "" }) as ListView
const profile: Profile = { call: "N0CALL", grid: "FN31", operator: "N0CALL", powerW: null, activity: "POTA US-9998", antenna: null, rig: null }
const good: Here = {
  profile, files: { backup: "/media/stick/log.adi", backupProblem: null }, lists: [list("parks", 2)], countries: true, live: null, streets: [], waiting: 0,
  bus: { connected: true, owner: "station", rig: { freqHz: 14_025_000, mode: "CW", stale: false } as RigView, clock: { source: "gps", offsetMs: 100, stale: false } },
}
const mark = (here: Here, name: string) => readiness(here, NOW).find((i) => i.name === name)?.mark

test("a computer with everything is ready, and says what is only optional", () => {
  assert.equal(readyLine(readiness(good, NOW)), "Ready to go offline")
  assert.deepEqual([mark(good, "Summits"), mark(good, "US calls"), mark(good, "Shared log")], ["extra", "extra", undefined])
})

test("what will be missed comes first", () => {
  const bare: Here = { ...good, profile: { ...profile, grid: null }, files: { backup: null, backupProblem: null }, lists: [], countries: false, waiting: 2, bus: { connected: false, owner: null, rig: null } }
  const items = readiness(bare, NOW)
  assert.deepEqual(items.filter((i) => i.mark === "missing").map((i) => i.name), ["Backup", "Parks"])
  assert.deepEqual(items.slice(0, 2).map((i) => i.mark), ["missing", "missing"])
  assert.equal(readyLine(items), "2 missing, 4 worth a look")
  assert.equal(mark({ ...bare, profile: null }, "Station"), "missing")
  // At home a park list is not needed as much. For a summit, its own list is.
  assert.equal(mark({ ...bare, profile: { ...profile, activity: null } }, "Parks"), "look")
  assert.equal(mark({ ...bare, profile: { ...profile, activity: "SOTA W1/HA-001" } }, "Summits"), "missing")
})

test("old lists, a wrong clock and a silent radio are worth a look", () => {
  assert.equal(mark({ ...good, lists: [list("parks", 31)] }, "Parks"), "look")
  const clock = (offsetMs: number | null, stale = false) => mark({ ...good, bus: { ...good.bus, clock: { source: "gps", offsetMs, stale } } }, "Clock")
  assert.deepEqual([clock(0), clock(-501), clock(700), clock(0, true), clock(null)], ["ready", "look", "look", "look", "look"])
  assert.equal(mark({ ...good, bus: { ...good.bus, rig: { ...good.bus.rig!, stale: true } } }, "Radio"), "look")
})

test("the shared log names who lacks contacts", () => {
  const computer = (name: string, behind: number | null, own = false) => ({ id: name, name, behind, heard: null, own })
  const live = (state: "together" | "lost" | "closed", computers: ReturnType<typeof computer>[]) => readiness({ ...good, live: { state, computers } }, NOW).find((i) => i.name === "Shared log")
  assert.equal(live("closed", []), undefined)
  assert.equal(live("together", [computer("Here", 0, true), computer("Tent 2", 0)])?.mark, "ready")
  assert.match(live("together", [computer("Tent 2", 3), computer("Tent 3", null)])!.says, /Tent 2, Tent 3 do not/)
  assert.equal(live("lost", [])?.mark, "look")
})

test("a kept street map is named, and one with gaps is worth a look", () => {
  const area = { id: 1, name: "Camp", have: 9, of: 9, bytes: 1 }
  const says = (streets: Here["streets"]) => readiness({ ...good, streets }, NOW).find((i) => i.name === "Map")!
  assert.deepEqual([says([]).says, says([area]).says], ["Built in", "Built in, with the street map of Camp"])
  assert.equal(says([area, { ...area, have: 2, name: "Lake" }]).mark, "look")
})
