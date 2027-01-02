import assert from "node:assert/strict"
import test from "node:test"

import { NO_BUS, rigDial, type BusView } from "./bus.ts"
import { nextLine } from "./entry.ts"
import { busOf, freeSerial, onDial } from "./two-radios.ts"

const bus: BusView = {
  ...NO_BUS, connected: true, messages: true,
  rig: { freqHz: 14_025_000, mode: "CW", stale: false },
  decoderRig: { freqHz: 14_074_000, mode: "FT8", stale: false },
  radios: [{ name: "Second", freqHz: 7_030_000, mode: "cw", answers: true, transmits: false, follows: null, messages: false }],
}

test("each line sees its own radio", () => {
  assert.equal(busOf(bus, ""), bus)
  const second = busOf(bus, "Second")
  assert.deepEqual(rigDial(second), { freqHz: 7_030_000, mode: "CW" })
  assert.equal(second.messages, false)
  // Neither a silent radio nor a lost one is replaced by another.
  const silent = { ...bus, radios: [{ ...bus.radios![0]!, answers: false }] }
  assert.equal(rigDial(busOf(silent, "Second")), null)
  assert.equal(rigDial(busOf(bus, "Third")), null)
})

test("a line comes back on the dial its radio has now", () => {
  const line = { ...nextLine({ freqHz: 7_010_000, mode: "SSB", myRef: "" }), call: "K1ABC" }
  const back = onDial(line, busOf(bus, "Second"))
  assert.deepEqual([back.call, back.freqHz, back.mode, back.rstSent], ["K1ABC", 7_030_000, "CW", "599"])
  assert.equal(onDial(line, busOf(bus, "Third")), line)
})

test("two lines never send one serial number", () => {
  const held = { slot: "X|", n: 12 }
  assert.equal(freeSerial(12, "X|", held), 13)
  assert.equal(freeSerial(14, "X|", held), 14)
  assert.equal(freeSerial(12, "X|20M", held), 12, "each band counts for itself")
  assert.equal(freeSerial(12, "X|", null), 12)
  assert.equal(freeSerial(null, null, null), null)
})
