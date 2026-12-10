import { test } from "node:test"
import assert from "node:assert/strict"
import { clampSeconds, playedLength, recordingFrames, recordingSeconds } from "./src/player.ts"
import { appendChars, charsBetween, joinChars, mergeChannels, trimChars } from "./src/timed-copy.ts"
import type { Channel, TimedChar } from "./src/types.ts"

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
  const chars = timed("CQ DE W8AXAA", 1)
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

test("chunk characters move to recording time and keep only their window", () => {
  const chars = timed("ABCDEF", 0, 1)
  assert.deepEqual(charsBetween(chars, 2, 4, 86), [
    { ch: "C", timeSec: 88 },
    { ch: "D", timeSec: 89 },
  ])
  assert.equal(joinChars(trimChars(timed("  K1AXZT ", 0))), "K1AXZT")
})

test("appending squeezes blanks and adds a missing space", () => {
  assert.equal(joinChars(appendChars(timed("CQ", 0), timed("DE", 5))), "CQ DE")
  assert.equal(joinChars(appendChars(timed("CQ ", 0), timed(" DE", 5))), "CQ DE")
  const joined = appendChars(timed("CQ", 0), timed("DE", 5))
  assert.equal(joined[2].timeSec, 5)
})

test("stitched chunks keep timed copy aligned with the text", () => {
  const channel = (text: string, start: number, hz = 900): Channel => ({
    id: 1,
    frequencyHz: hz,
    wpm: 22,
    snrDb: 10,
    text,
    chars: timed(text, start),
    callsigns: [],
  })
  let merged = mergeChannels([], [channel("CQ CQ DE W8AXAA", 0), channel("TEST K1AXZT", 1, 1500)])
  merged = mergeChannels(merged, [channel("W8AXAA K", 88, 930)])
  assert.equal(merged.length, 2)
  assert.equal(merged[0].text, "CQ CQ DE W8AXAA W8AXAA K")
  assert.equal(joinChars(merged[0].chars!), merged[0].text)
  assert.equal(merged[0].chars!.at(-1)!.timeSec, 88 + 5 * 0.5)
  // A chunk without timing falls back to plain text.
  merged = mergeChannels(merged, [{ ...channel("TU", 0, 1490), chars: undefined }])
  assert.equal(merged[1].text, "TEST K1AXZT TU")
  assert.equal(merged[1].chars, undefined)
})
