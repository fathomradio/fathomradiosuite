import { test } from "node:test"
import assert from "node:assert/strict"
import { seam, SliceCopy, sliceStarts } from "./src/slices.ts"
import { joinChars } from "./src/timed-copy.ts"
import type { Channel, Spot, TimedChar } from "./src/types.ts"

const timed = (text: string, start: number, step = 0.5): TimedChar[] =>
  [...text].map((ch, i) => ({ ch, timeSec: start + i * step }))

const channel = (chars: TimedChar[], hz = 900): Channel => ({
  id: 1,
  frequencyHz: hz,
  wpm: 22,
  snrDb: 10,
  text: joinChars(chars),
  chars,
  callsigns: [],
})

const spot = (callsign: string, text: string, hz = 900): Spot => ({
  callsign,
  frequencyKhz: 7000,
  frequencyHz: hz,
  wpm: 22,
  snrDb: 10,
  timeUtc: "0000",
  text,
})

/** One sending cut into slices, each losing half a character at its edges. */
function sliced(text: string, length: number, overlap: number, step: number): Channel[] {
  const all = timed(text, 0, step)
  const copy = new SliceCopy()
  let out: Channel[] = []
  for (const start of sliceStarts(Math.ceil(text.length * step), length, overlap)) {
    const end = start + length
    const heard = all
      .filter((c) => c.timeSec >= start && c.timeSec < end)
      .map((c) => ({ ch: c.ch, timeSec: c.timeSec - start }))
    if (start > 0) heard[0] = { ...heard[0], ch: "E" }
    out = copy.add([channel(heard)], start, end)
  }
  return out
}

test("slices share the overlap and the last one is full length", () => {
  assert.deepEqual(sliceStarts(50, 90, 12), [0])
  assert.deepEqual(sliceStarts(90, 90, 12), [0])
  assert.deepEqual(sliceStarts(100, 90, 12), [0, 10])
  assert.deepEqual(sliceStarts(200, 90, 12), [0, 78, 110])
  assert.deepEqual(sliceStarts(0, 90, 12), [])
})

test("a sending cut into slices reads as it was sent", () => {
  const text = "THE RIVER STATION SENT A LONG REPORT ABOUT THE WEATHER AND ANTENNAWIRE ".repeat(8).trim()
  for (const step of [0.25, 0.5, 1.2, 2.4]) {
    const [copy, ...rest] = sliced(text, 90, 12, step)
    assert.equal(rest.length, 0)
    assert.equal(copy.text, text, `step ${step}`)
    assert.equal(joinChars(copy.chars!), copy.text)
    assert.ok(copy.chars!.every((c, i, all) => i === 0 || c.timeSec >= all[i - 1].timeSec))
  }
})

test("a cut inside a word adds no space", () => {
  const word = "ANTENNAWIRE"
  const cut = seam(timed(word, 80, 1), timed(word, 80, 1), 81, 89)
  assert.equal(cut.word, false)
  const copy = new SliceCopy()
  copy.add([channel(timed(word.slice(0, 10), 80, 1))], 0, 90)
  const [joined] = copy.add([channel(timed(word.slice(2), 4, 1))], 78, 168)
  assert.equal(joined.text, word)
})

test("a word gap in the shared part is where the copies join", () => {
  const cut = seam(timed("COIL WIRE", 80, 1), timed("COIL WIRE", 80.1, 1), 79, 89)
  assert.equal(cut.word, true)
  assert.ok(cut.at > 84 && cut.at <= 85)
})

test("copy heard by one slice only is kept", () => {
  const copy = new SliceCopy()
  copy.add([channel(timed("CQ", 10))], 0, 90)
  const [late] = copy.add([channel(timed("DE K1ABC", 2))], 78, 168)
  assert.equal(late.text, "CQ DE K1ABC")
  assert.equal(late.chars!.at(-1)!.timeSec, 78 + 2 + 7 * 0.5)
  const [gone] = copy.add([], 156, 246)
  assert.equal(gone.text, "CQ DE K1ABC")
})

test("stations stay apart and untimed copy falls back to text", () => {
  const copy = new SliceCopy()
  copy.add([channel(timed("CQ DE K1ABC", 0)), channel(timed("TEST K1AMXT", 1), 1500)], 0, 90)
  let out = copy.add([channel(timed("K1ABC K", 20), 915)], 78, 168)
  assert.deepEqual(out.map((c) => [c.id, c.text]), [[1, "CQ DE K1ABC K1ABC K"], [2, "TEST K1AMXT"]])
  out = copy.add([{ ...channel(timed("TU", 20), 1490), chars: undefined }], 156, 246)
  assert.equal(out[1].text, "TEST K1AMXT TU")
  assert.equal(out[1].chars, undefined)
})

test("two stations side by side keep their own copy", () => {
  const copy = new SliceCopy()
  copy.add([channel(timed("CQ DE K1ABC", 0), 900), channel(timed("TEST K1AMXT", 1), 925)], 0, 90)
  const out = copy.add([channel(timed("K1AMXT", 20), 920), channel(timed("K1ABC", 20), 903)], 78, 168)
  assert.deepEqual(out.map((c) => c.text), ["CQ DE K1ABC K1ABC", "TEST K1AMXT K1AMXT"])
})

test("a call in the shared seconds counts as one sending", () => {
  const copy = new SliceCopy()
  const call = timed("CQ DE K1ABC", 80, 0.8)
  copy.add([channel(call)], 0, 90)
  assert.equal(copy.fresh([spot("K1ABC", "CQ DE K1ABC")]).length, 1)
  const again = call.map((c) => ({ ...c, timeSec: c.timeSec - 78 }))
  copy.add([channel(again)], 78, 168)
  assert.deepEqual(copy.fresh([spot("K1ABC", "CQ DE K1ABC")]), [])
  // Sent once more after the shared part, it counts once more.
  const later = [...timed("CQ DE K1ABC", 2, 0.8), ...timed(" K1ABC", 20, 0.8)].map((c) => ({ ...c, timeSec: c.timeSec + 78 }))
  copy.add([channel(later.map((c) => ({ ...c, timeSec: c.timeSec - 78 })))], 156, 246)
  const [fresh] = copy.fresh([spot("K1ABC", "CQ DE K1ABC K1ABC")])
  assert.ok(fresh.text.includes("K1ABC"))
})
