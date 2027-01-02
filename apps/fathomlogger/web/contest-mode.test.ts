import assert from "node:assert/strict"
import { test } from "node:test"

import { closing, CqRun, MOST_CQS, nextStep, NO_WORD_MS, stepWords, TOO_LONG_MS } from "./contest-mode.ts"
import { DEFAULT_MESSAGES } from "./messages.ts"

test("one press works one step of a contact in a run", () => {
  assert.deepEqual(nextStep("run", " ", "", null), { key: "F1", log: false })
  assert.deepEqual(nextStep("run", "K1ABC", "", null), { key: "F2", log: false })
  assert.deepEqual(nextStep("run", "K1ABC", "3A CT", null), { key: "F2", log: false }, "they never got mine")
  assert.deepEqual(nextStep("run", "K1ABC", "", "K1ABC"), { key: "F8", log: false })
  assert.deepEqual(nextStep("run", "K1ABD", "", "K1ABC"), { key: "F2", log: false })
  assert.deepEqual(nextStep("run", "K1ABC", "3A CT", "K1ABC"), { key: "F3", log: true })
})

test("one press works one step of a contact when searching", () => {
  assert.deepEqual(nextStep("search", "", "", null), { key: null, log: false })
  assert.deepEqual(nextStep("search", "K1ABC", "05", null), { key: "F4", log: false })
  assert.deepEqual(nextStep("search", "K1ABC", "", "K1ABC"), { key: "F4", log: false })
  assert.deepEqual(nextStep("search", "K1ABC", "05", "K1ABC"), { key: "F2", log: true })
})

test("the entry line says what Enter sends", () => {
  const { cw } = DEFAULT_MESSAGES
  assert.equal(stepWords(nextStep("run", "", "", null), cw, "run", true), "Enter: F1 CQ, again until you type")
  assert.equal(stepWords(nextStep("run", "K1ABC", "1", "K1ABC"), cw, "run", true), "Enter: F3 TU and log")
  assert.equal(stepWords(nextStep("search", "", "", null), cw, "search", true), "Enter: type the call you hear")
})

test("a call put right is said again at the end", () => {
  assert.equal(closing("TU {MYCALL}", "K1ABD", "K1ABC"), "{CALL} TU {MYCALL}")
  assert.equal(closing("TU {MYCALL}", "K1ABC", "K1ABC"), "TU {MYCALL}")
  assert.equal(closing("{CALL} TU", "K1ABD", "K1ABC"), "{CALL} TU")
})

const word = (requestId: string, phase: "sending" | "sent" | "stopped" | "refused", note = "") => ({ requestId, phase, note })

test("a CQ repeats only after the last one ended and a pause", () => {
  const run = new CqRun(3)
  assert.equal(run.step(null, 0), null)
  run.start("a", 0)
  assert.equal(run.step(word("other", "sent"), 100), null, "not ours")
  assert.equal(run.step(word("a", "sending"), 200), null)
  assert.equal(run.step(word("a", "sending"), 60_000), null, "a long message goes on")
  assert.equal(run.step(word("a", "sent"), 61_000), null)
  assert.equal(run.left(61_500), 3)
  assert.equal(run.step(word("a", "sent"), 63_999), null)
  assert.equal(run.step(word("a", "sent"), 64_000), "cq")
  assert.equal(run.step(word("a", "sent"), 64_100), null, "asked once")
  run.went("b", 64_100)
  assert.equal(run.step(word("a", "sent"), 64_200), null, "the end of the one before is not the end of this")
  assert.equal(run.step(word("b", "sending"), 64_300), null)
  run.stop()
  assert.equal(run.step(word("b", "sent"), 70_000), null)
  run.went("late", 70_000)
  assert.equal(run.on, false, "a stop is not undone by a late answer")
})

test("a run ends at any sign of trouble and does not start again", () => {
  const ends: [string, (run: CqRun) => ReturnType<CqRun["step"]>, RegExp][] = [
    ["refused", (r) => r.step(word("a", "refused", "not armed"), 100), /not armed/],
    ["stopped", (r) => r.step(word("a", "stopped", "the station went away"), 100), /went away/],
    ["silent", (r) => r.step(null, NO_WORD_MS + 1), /armed/],
    ["endless", (r) => { r.step(word("a", "sending"), 10); return r.step(word("a", "sending"), TOO_LONG_MS + 1) }, /ended/],
    ["asleep", (r) => { r.step(word("a", "sent"), 10); return r.step(word("a", "sent"), 3_600_000) }, /asleep/],
    ["lost", (r) => { r.step(word("a", "sent"), 10); r.step(word("a", "sent"), 3_010); return r.step(null, 3_011 + NO_WORD_MS) }, /did not take/],
  ]
  for (const [name, act, why] of ends) {
    const run = new CqRun(3)
    run.start("a", 0)
    const end = act(run)
    assert.ok(end && end !== "cq", name)
    assert.match(end.ended, why)
    assert.equal(run.on, false)
    assert.equal(run.step(word("a", "sent"), 9_000_000), null)
  }
})

test("a run nobody attends falls silent", () => {
  const run = new CqRun(1)
  let now = 0
  run.start("0", now)
  for (let n = 0; ; n++) {
    const end = run.step(word(String(n), "sent"), (now += 5_000))
    if (end && end !== "cq") {
      assert.equal(n + 1, MOST_CQS)
      assert.match(end.ended, /no key pressed/)
      break
    }
    assert.equal(run.step(null, (now += 1_000)), "cq")
    run.went(String(n + 1), now)
  }
})
