import assert from "node:assert/strict"
import test from "node:test"
import { SnrHistory, markLabel } from "./src/snr-history.ts"

test("lines fold into one peak per second", () => {
  const history = new SnrHistory(60)
  history.push([10, 14, 12], 1_000)
  history.push([18], 1_500)
  history.push([9], 2_100)
  history.push([Number.NaN], 3_000)
  assert.deepEqual(history.points, [
    { sec: 1, db: 18 },
    { sec: 2, db: 9 },
  ])
  assert.deepEqual(history.stats(), { now: 9, peak: 18, mean: 13.5 })
})

test("old seconds fall out of the window", () => {
  const history = new SnrHistory(10)
  for (let sec = 0; sec < 30; sec += 1) history.push([sec], sec * 1000)
  assert.equal(history.points.length, 10)
  assert.equal(history.points[0].sec, 20)
})

test("marks split the history into A/B stretches", () => {
  const history = new SnrHistory(120)
  history.mark(0)
  for (let sec = 0; sec < 10; sec += 1) history.push([20], sec * 1000)
  history.mark(10_000)
  for (let sec = 10; sec < 20; sec += 1) history.push([26], sec * 1000)
  const segments = history.segments()
  assert.deepEqual(
    segments.map((segment) => [segment.label, segment.mean]),
    [
      ["A", 20],
      ["B", 26],
    ],
  )
  history.clear()
  assert.equal(history.points.length, 0)
  assert.equal(history.marks.length, 0)
  assert.equal(history.mark(0).label, "A")
})

test("mark labels never repeat, past Z and after old marks are trimmed", () => {
  assert.deepEqual([0, 1, 25, 26, 27, 51, 52, 701, 702].map(markLabel), ["A", "B", "Z", "AA", "AB", "AZ", "BA", "ZZ", "AAA"])
  const history = new SnrHistory(60)
  const labels: string[] = []
  for (let i = 0; i < 40; i += 1) {
    history.push([10], i * 10_000)
    labels.push(history.mark(i * 10_000).label)
  }
  assert.equal(new Set(labels).size, 40)
  assert.ok(history.marks.length < 40)
  history.clear()
  assert.equal(history.mark(0).label, "A")
})
