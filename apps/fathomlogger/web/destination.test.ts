import assert from "node:assert/strict"
import { test } from "node:test"

import { NO_BUS, type Decoder } from "./bus.ts"
import { decoderProblem, destinationOf, destinationText } from "./destination.ts"

const spot = { call: "K1ABC", freqHz: 14_075_200, mhz: "14.0752", band: "20M", mode: "FT8" }
const decoder: Decoder = { program: "WSJT-X", dialHz: 14_074_000, mode: "FT8", myCall: "N0CALL", dxCall: "", txEnabled: false, transmitting: false, txMessage: "", periodS: 15 }
const holder = { name: "N3FJP", connected: true, radio: true, tune: true }

test("the station's radio comes first, then another program's, then a decoder", () => {
  const all = { ...NO_BUS, connected: true, owner: "station", holder, decoders: [decoder], fills: true }
  assert.equal(destinationOf(spot, all).to, "radio")
  assert.equal(destinationOf(spot, { ...all, owner: null }).to, "program")
  const only = destinationOf(spot, { ...all, owner: null, holder: null })
  assert.equal(only.to, "decoder")
  assert.equal(destinationText(only, spot), "Ctrl+Enter fills K1ABC in at WSJT-X. You start it there")
  assert.equal(destinationOf(spot, all, "The frequency is held").to, "none")
})

test("a spot that cannot be tuned says why, for each that could have been", () => {
  const bus = { ...NO_BUS, connected: true, holder: { ...holder, tune: false }, decoders: [{ ...decoder, txEnabled: true }, { ...decoder, program: "Two", dialHz: 7_074_000 }], fills: true }
  const d = destinationOf(spot, bus)
  assert.deepEqual(d, { to: "line", why: ["The station has no radio", "N3FJP may not be tuned from here", "WSJT-X is set to transmit", "Two is on 40M FT8"] })
  assert.match(destinationText(d, spot), /^Ctrl\+Enter only copies K1ABC, 14.0752 FT8\. The station has no radio\. N3FJP/)
  assert.equal(destinationText(destinationOf(spot, NO_BUS), spot), "Ctrl+Enter only copies K1ABC, 14.0752 FT8. The station is not running")
})

test("a decoder takes only what it can hear", () => {
  assert.equal(decoderProblem(decoder, spot, true), null)
  assert.match(decoderProblem(decoder, { ...spot, mode: "CW" }, true)!, /on 20M FT8/)
  assert.match(decoderProblem(decoder, { ...spot, freqHz: 14_090_000 }, true)!, /elsewhere/)
  assert.match(decoderProblem(decoder, spot, false)!, /too old/)
  assert.match(decoderProblem({ ...decoder, dialHz: 0, mode: "" }, spot, true)!, /no known band/)
})
