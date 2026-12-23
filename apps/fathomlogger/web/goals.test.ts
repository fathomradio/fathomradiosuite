import assert from "node:assert/strict"
import { test } from "node:test"

import type { AwardSlots } from "./api.ts"
import type { SpotRow } from "./bus.ts"
import { addGoal, goalName, goalsFor, progressOf, readGoals, saveGoals, type Goal } from "./goals.ts"

const goal = (over: Partial<Goal> = {}): Goal => ({ award: "was", band: "", mode: "", target: 2, paused: false, ...over })
const slot = (key: string, worked: boolean, confirmed: boolean, cells: (boolean | null)[], granted = false) => ({ name: key, key, worked, confirmed, granted, cells })
const list: AwardSlots = {
  bands: ["40M", "20M"],
  complete: true,
  slots: [slot("CT", true, true, [true, false]), slot("MA", true, false, [null, false]), slot("NY", false, false, [null, null])],
}

test("a goal goes from progress to worked, enough and all", () => {
  const state = (over: Partial<Goal>, of = list) => progressOf(goal(over), of).state
  assert.equal(state({ target: 3 }), "progress")
  assert.equal(state({ target: 2 }), "worked")
  assert.equal(state({ target: 1 }), "qualified")
  assert.equal(state({ target: 1 }, { ...list, slots: list.slots.slice(0, 1) }), "complete")
  assert.equal(state({ target: 1 }, { ...list, slots: list.slots.slice(0, 1), complete: false }), "qualified", "the rest is not known")
  assert.equal(state({ target: 2 }, { ...list, slots: list.slots.slice(0, 1) }), "progress")
  assert.equal(state({ target: 2 }, { ...list, slots: [list.slots[0], slot("MA", true, false, [null, false], true)] }), "complete", "granted credit")
})

test("one band counts by itself, and a band not worked has nothing", () => {
  const on = (band: string) => { const p = progressOf(goal({ band }), list); return [p.worked, p.confirmed] }
  assert.deepEqual(on("20M"), [["CT", "MA"], []])
  assert.deepEqual(on("40M"), [["CT"], ["CT"]])
  assert.deepEqual(on("10M"), [[], []])
})

test("Antarctica does not count toward continents", () => {
  const six = { ...list, slots: [slot("AN", true, true, [true, null]), slot("EU", true, true, [true, null])] }
  assert.deepEqual(progressOf(goal({ award: "continents" }), six).confirmed, ["EU"])
})

test("goals are kept once each, and one that cannot be read is left out", () => {
  let saved: string | null = null
  const store = { getItem: () => saved, setItem: (_: string, value: string) => { saved = value } }
  const goals = addGoal(addGoal([goal()], goal({ band: "20M", paused: true })), goal())
  assert.equal(goals.length, 2)
  assert.equal(goalName(goals[1]), "2 US states on 20M")
  saveGoals(store, goals)
  assert.deepEqual(readGoals(store), goals)
  saved = JSON.stringify([goal(), null, 7, goal({ target: 0 }), goal({ band: "7M" }), { ...goal(), award: "moon" }, goal()])
  assert.deepEqual(readGoals(store), [goal()])
  for (saved of ["{", "7", "null"]) assert.deepEqual(readGoals(store), [])
})

test("parks need no confirmation, and credit says nothing about a mode", () => {
  const parks = { ...list, complete: false, slots: [slot("US-9998", true, false, [null, false])] }
  assert.equal(progressOf(goal({ award: "parks", target: 1 }), parks).state, "qualified")
  const granted = { ...list, slots: [slot("CT", true, false, [false, null], true)] }
  assert.deepEqual([progressOf(goal(), granted).confirmed, progressOf(goal({ mode: "CW" }), granted).confirmed], [["CT"], []])
  assert.equal(goalName(goal({ band: "20M", mode: "CW" })), "2 US states on 20M CW")
})

test("a spot names the goals it would bring closer", () => {
  const spot: SpotRow = {
    call: "K1ABC", freqHz: 14_025_000, mhz: "14.025", band: "20M", mode: "CW", sources: [], reporter: "N0CALL", comment: "", heardMs: 1, dupe: false, needs: [],
    grid: "FN31pr", dxcc: 291, activations: [{ program: "POTA", reference: "US-9998", name: null, status: "new" }],
  }
  const grids: AwardSlots = { bands: ["20M"], complete: false, slots: [slot("FN31", true, false, [false])] }
  const said = (g: Goal, confirmed = false, of = grids) => goalsFor(spot, [{ goal: g, progress: progressOf(g, of) }], confirmed).length
  assert.equal(said(goal({ award: "grids" })), 0, "worked already")
  assert.equal(said(goal({ award: "grids" }), true), 1, "not confirmed yet")
  assert.equal(said(goal({ award: "grids", band: "40M" })), 0, "another band")
  assert.equal(said(goal({ award: "grids", mode: "Phone" }), true), 0, "another mode")
  const none = { ...grids, slots: [] }
  assert.deepEqual(["dxcc", "parks", "summits", "was"].map((award) => said(goal({ award: award as Goal["award"] }), false, none)), [1, 1, 0, 0])
  assert.equal(said(goal({ award: "dxcc", target: 1 }), false, { ...none, slots: [slot("1", true, true, [true])] }), 0, "enough confirmed")
})
