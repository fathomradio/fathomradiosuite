import { test } from "node:test"
import assert from "node:assert/strict"
import { squelchChannels, type SquelchState } from "./src/squelch.ts"
import type { Channel } from "./src/types.ts"

const ch = (id: number, snrDb: number): Channel => ({ id, frequencyHz: 600 + id, wpm: 24, snrDb, text: "CQ", callsigns: [] })

test("noise channels at 0 to 2 dB never show; a real signal opens after two passes", () => {
  const state: SquelchState = new Map()
  for (let pass = 0; pass < 20; pass += 1) {
    const { shown, heard } = squelchChannels([ch(1, 0), ch(2, 2.1), ch(3, 0.5)], 3, state)
    assert.equal(shown.length, 0)
    assert.equal(heard, 3)
  }
  assert.equal(squelchChannels([ch(9, 7)], 3, state).shown.length, 0)
  assert.deepEqual(squelchChannels([ch(9, 7)], 3, state).shown.map((c) => c.id), [9])
})

test("an open channel holds through a fade and closes well below the squelch", () => {
  const state: SquelchState = new Map()
  squelchChannels([ch(4, 6)], 3, state)
  squelchChannels([ch(4, 6)], 3, state)
  assert.equal(squelchChannels([ch(4, 1)], 3, state).shown.length, 1)
  assert.equal(squelchChannels([ch(4, -0.5)], 3, state).shown.length, 0)
  // Closed again: it needs two passes to reopen.
  assert.equal(squelchChannels([ch(4, 6)], 3, state).shown.length, 0)
  assert.equal(squelchChannels([ch(4, 6)], 3, state).shown.length, 1)
})

test("0 dB shows every channel and gone channels are forgotten", () => {
  const state: SquelchState = new Map()
  assert.equal(squelchChannels([ch(1, 0), ch(2, 0)], 0, state).shown.length, 2)
  squelchChannels([ch(5, 9)], 3, state)
  squelchChannels([], 3, state)
  assert.equal(state.size, 0)
})

test("printed characters are counted once per channel", async () => {
  const { countDecode } = await import("./src/squelch.ts")
  const counters = { heard: 0, shown: 0, chars: 0, unconfirmed: 0, levelDbfs: null as number | null, lengths: new Map<number, number>() }
  countDecode(counters, 5, [{ ...ch(1, 9), text: "CQ CQ" }], -31)
  countDecode(counters, 5, [{ ...ch(1, 9), text: "CQ CQ DE" }])
  assert.equal(counters.chars, 6)
  assert.equal(counters.heard, 5)
  assert.equal(counters.shown, 1)
  assert.equal(counters.levelDbfs, -31)
})
