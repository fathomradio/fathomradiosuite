import { test } from "node:test"
import assert from "node:assert/strict"
import { clampSeconds, playedLength, recordingFrames, recordingSeconds } from "./src/player.ts"
import { appendChars, joinChars, trimChars } from "./src/timed-copy.ts"
import type { TimedChar } from "./src/types.ts"

const timed = (text: string, start: number, step = 0.5): TimedChar[] =>
  [...text].map((ch, i) => ({ ch, timeSec: start + i * step }))

test("recording length counts I/Q pairs as one frame", () => {
  assert.equal(recordingSeconds({ samples: new Float32Array(16000), sampleRate: 8000, iq: false }), 2)
  assert.equal(recordingFrames({ samples: new Float32Array(16000), sampleRate: 8000, iq: true }), 8000)
  assert.equal(recordingSeconds({ samples: new Float32Array(16000), sampleRate: 8000, iq: true }), 1)
})

test("seek positions stay inside the recording", () => {
  assert.equal(clampSeconds(-3, 10), 0)
  assert.equal(clampSeconds(12, 10), 10)
  assert.equal(clampSeconds(Number.NaN, 10), 0)
  assert.equal(clampSeconds(4.5, 10), 4.5)
})

test("played length follows the character times", () => {
  const chars = timed("CQ DE W8IXAA", 1)
  const text = joinChars(chars)
  assert.equal(playedLength(chars, text.length, text, 0), 0)
  assert.equal(playedLength(chars, text.length, text, 1), 1)
  assert.equal(playedLength(chars, text.length, text, 2.6), 4)
  assert.equal(playedLength(chars, text.length, text, 99), text.length)
  // The pane may show only the tail of a long copy.
  assert.equal(playedLength(chars, text.length, text.slice(3), 2.6), 1)
  assert.equal(playedLength(chars, text.length, text.slice(3), 1), 0)
  // Untimed or mismatched copy counts as heard.
  assert.equal(playedLength(undefined, text.length, text, 0), text.length)
  assert.equal(playedLength(chars, text.length + 1, text, 0), text.length)
})

test("blank ends are trimmed", () => {
  assert.equal(joinChars(trimChars(timed("  K1AMXT ", 0))), "K1AMXT")
})

test("appending squeezes blanks and adds a missing space", () => {
  assert.equal(joinChars(appendChars(timed("CQ", 0), timed("DE", 5))), "CQ DE")
  assert.equal(joinChars(appendChars(timed("CQ ", 0), timed(" DE", 5))), "CQ DE")
  const joined = appendChars(timed("CQ", 0), timed("DE", 5))
  assert.equal(joined[2].timeSec, 5)
})
