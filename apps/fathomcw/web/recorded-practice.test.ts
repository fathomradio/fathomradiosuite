import assert from "node:assert/strict"
import test from "node:test"

import { lessonSignals, toScore } from "./src/recorded-practice.ts"
import type { Channel } from "./src/types.ts"

function channel(id: number, text: string): Channel {
  return { id, frequencyHz: 600 + id, wpm: 20, snrDb: 20, text, callsigns: [], chars: [...text].map((ch, n) => ({ ch, timeSec: 1 + n * 0.5 })) }
}

test("a signal is cut at words, and a short one is left out", () => {
  const found = lessonSignals([channel(1, "CQ CQ DE K1AMXT K1AMXT PSE K"), channel(2, "TU EE")], 8)
  assert.deepEqual(found.map((s) => s.channel.id), [1])
  assert.deepEqual(found[0]!.parts.map((p) => p.words.join(" ")), ["CQ CQ DE K1AMXT", "K1AMXT PSE K"])
  const [first, second] = found[0]!.parts
  assert.equal(first!.fromS, 0)
  assert.ok(second!.fromS > 7.5 && second!.fromS < 9, "after the word before, and before the first letter ends")
  assert.equal(lessonSignals([channel(1, "CQ CQ DE K1AMXT K1AMXT PSE K")], Infinity)[0]!.parts.length, 1)
})

test("what stands where a word was not read does not count", () => {
  assert.deepEqual(toScore(["CQ", "**X*T", "TU"], "cq k1amxt tu"), { sent: "CQTU", written: "CQTU" })
  assert.deepEqual(toScore(["CQ", "K1*T", "TU"], "cq tu"), { sent: "CQTU", written: "CQTU" })
  assert.deepEqual(toScore(["CQ", "**", "TU"], "cx tu"), { sent: "CQTU", written: "CXTU" })
  // It does not swallow everything that was made up.
  assert.equal(toScore(["CQ", "*", "TU"], "cq abcdefgh tu").written.length, 4 + 5)
  assert.deepEqual(toScore(["TU", "<SK>"], "TU sk"), { sent: "TUSK", written: "TUSK" })
})
