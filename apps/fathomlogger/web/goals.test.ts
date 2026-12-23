import assert from "node:assert/strict"
import { test } from "node:test"

import type { AwardSlots } from "./api.ts"
import { addGoal, goalName, progressOf, readGoals, saveGoals, type Goal } from "./goals.ts"

const goal = (over: Partial<Goal> = {}): Goal => ({ award: "was", band: "", target: 2, paused: false, ...over })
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
