import assert from "node:assert/strict"
import { test } from "node:test"
import { addLesson, keyFor, NEW_PRACTICE, readPractice, weakest, type LessonScore } from "./src/practice.ts"

const score: LessonScore = {
  accuracy: 0.9, sent: 60, copied: 54, missed: 6, extra: 0,
  characters: { K: [30, 30], R: [30, 24] }, confused: [["R", "K", 6]], level: 3,
}

test("saved practice reads back, and damage is put right", () => {
  const saved = addLesson({ ...NEW_PRACTICE, charWpm: 25, key: "straight" }, score)
  assert.deepEqual(readPractice(JSON.stringify(saved)), saved)
  for (const bad of [null, "", "{", "null", "[]", "7"]) assert.deepEqual(readPractice(bad), NEW_PRACTICE)
  const fixed = readPractice(JSON.stringify({ level: 99, count: -4, charWpm: 10, overallWpm: 30, kind: "x", totals: { K: [3, 9], R: [4, 2], S: "no" } }))
  assert.equal(fixed.level, 42)
  assert.equal(fixed.count, 1)
  assert.equal(fixed.overallWpm, 10)
  assert.equal(fixed.kind, "groups")
  assert.deepEqual(fixed.totals, { R: [4, 2] })
})

test("lessons add up", () => {
  const twice = addLesson(addLesson(NEW_PRACTICE, score), { ...score, level: 4 })
  assert.equal(twice.lessons, 2)
  assert.equal(twice.level, 4)
  assert.deepEqual(twice.totals, { K: [60, 60], R: [60, 48] })
  assert.deepEqual(weakest({ ...twice.totals, S: [10, 1] }), [["S", 0.1], ["R", 0.8]])
})

test("keyboard keys work the key in use", () => {
  assert.equal(keyFor("Space", "straight", false), "key")
  assert.equal(keyFor("Space", "a", false), null)
  assert.deepEqual([keyFor("ControlLeft", "b", false), keyFor("BracketRight", "b", false)], ["dit", "dah"])
  assert.deepEqual([keyFor("ControlLeft", "b", true), keyFor("BracketRight", "b", true)], ["dah", "dit"])
  assert.equal(keyFor("KeyA", "b", false), null)
})
