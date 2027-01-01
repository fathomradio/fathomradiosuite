import assert from "node:assert/strict"
import { test } from "node:test"

import { nextLine } from "./entry.ts"
import { appWords, connectedApps, moveSpot, newDrafts, newGrid, spotKey, NO_BUS, rigDial, followedDecoder, following, followPick, type BusView, type Decoder } from "./bus.ts"

const live: BusView = {
  ...NO_BUS,
  connected: true,
  peers: ["fathomcw", "fathomdigital"],
  owner: "fathomcw",
  rig: { freqHz: 14_025_000, mode: "cw", stale: false },
}

test("only connected apps are listed, and the owner of the radio is marked", () => {
  assert.deepEqual(connectedApps(NO_BUS), [])
  assert.deepEqual(connectedApps({ ...live, connected: false }), [])
  assert.deepEqual(connectedApps({ ...live, peers: [], owner: null }), [])
  assert.deepEqual(connectedApps(live), [{ label: "FathomCW", owner: true }, { label: "FathomDigital", owner: false }])
  assert.deepEqual(connectedApps({ ...live, peers: ["fathomsatellite", "fathomsdr", "other"], owner: null }).map((a) => a.label), ["FathomSDR", "FathomSatellite"])
  assert.equal(appWords({ label: "FathomCW", owner: true }), "FathomCW: connected, and controls the radio")
  assert.equal(appWords({ label: "FathomCW", owner: false }), "FathomCW: connected")
})

test("a decoder that reports over UDP is listed once, by its own name", () => {
  const decoder = (program: string): Decoder => ({ program, dialHz: 14_074_000, mode: "FT8", myCall: "N0CALL", dxCall: "", txEnabled: false, transmitting: false, txMessage: "", periodS: 15 })
  const decoders = ["WSJT-X", "fathomdigital", "fathomdigital Portable", "WSJT-X - portable"].map(decoder)
  assert.deepEqual(connectedApps({ ...live, peers: ["fathomdigital"], owner: null, decoders }).map((a) => a.label), ["FathomDigital", "WSJT-X", "WSJT-X - portable"])
  assert.deepEqual(connectedApps({ ...live, peers: ["wsjt-x"], owner: null, decoders: [decoder("WSJT-X")] }).map((a) => a.label), ["WSJT-X"])
})

test("only a fresh reading of an open radio fills the dial", () => {
  assert.deepEqual(rigDial(live), { freqHz: 14_025_000, mode: "CW" })
  assert.equal(rigDial({ ...live, rig: { ...live.rig!, stale: true } }), null)
  assert.equal(rigDial({ ...live, rig: null }), null)
  assert.equal(rigDial({ ...live, connected: false }), null)
  // A contest logger's radio counts only while the station has none.
  const contestRig = { freqHz: 7_030_000, mode: "cw", stale: false }
  assert.deepEqual(rigDial({ ...live, contestRig }), { freqHz: 14_025_000, mode: "CW" })
  assert.equal(rigDial({ ...live, rig: { ...live.rig!, stale: true }, contestRig }), null)
  assert.deepEqual(rigDial({ ...live, connected: false, contestRig }), { freqHz: 7_030_000, mode: "CW" })
})

test("spot selection stays inside the list", () => {
  assert.equal(moveSpot(-1, 1, 3), 0)
  assert.equal(moveSpot(-1, -1, 3), 2)
  assert.equal(moveSpot(2, 1, 3), 2)
  assert.equal(moveSpot(0, -1, 3), 0)
  assert.equal(moveSpot(1, 1, 0), -1)
})

test("new arrivals cannot redirect a selected spot", () => {
  const spot = { call: "K1ABC", freqHz: 7024000, heardMs: 100, mode: "CW", band: "40m",
    mhz: "7.024", sources: ["suite"], reporter: "W1AMXY", comment: "", dupe: false, needs: [], activations: [] }
  const selected = spotKey(spot)
  const newer = { ...spot, heardMs: 200 }
  assert.equal([newer, spot].findIndex(s => spotKey(s) === selected), 1)
  assert.notEqual(spotKey({ ...spot, freqHz: 7025000 }), selected)
  assert.notEqual(spotKey({ ...spot, call: "K1AMXT" }), selected)
})

test("a contact from another app opens once, however often the view repeats it", () => {
  const spot = { call: "K1ABC", freqHz: 7_030_100, mhz: "7.0301", band: "40M", mode: "CW", sources: ["suite"], reporter: "fathomcw", comment: "", heardMs: 1, dupe: false, needs: [], activations: [] }
  const seen = new Set<string>()
  const one = { id: "fathomcw/1", spot }
  assert.deepEqual(newDrafts([one], seen), [one])
  assert.deepEqual(newDrafts([one], seen), [])
  assert.deepEqual(newDrafts([one, { id: "fathomcw/2", spot }], seen).map((d) => d.id), ["fathomcw/2"])
})

test("a GPS square is offered only when the profile has another one or none", () => {
  assert.equal(newGrid("FN32ab", "FN31"), "FN32ab")
  assert.equal(newGrid("FN31pr", "FN31"), null, "the same place, told more exactly")
  assert.equal(newGrid("FN31pr", "fn31PR"), null)
  assert.equal(newGrid("FN31pr", "FN31pr21"), null)
  assert.equal(newGrid("FN31pr", "FN31ab"), "FN31pr")
  assert.equal(newGrid("FN31pr", " "), "FN31pr")
  assert.equal(newGrid(null, "FN31"), null)
})

test("the decoder that transmits is followed, and stays until another one does", () => {
  const d = (program: string, transmitting: boolean, dialHz = 7_074_000): Decoder => ({ program, dialHz, mode: "FT8", myCall: "", dxCall: "", txEnabled: transmitting, transmitting, txMessage: "", periodS: 15 })
  assert.equal(followedDecoder([d("one", false), d("two", false)], null), null)
  assert.equal(followedDecoder([d("one", false), d("two", true)], null), "two")
  assert.equal(followedDecoder([d("one", false), d("two", false)], "two"), "two")
  assert.equal(followedDecoder([d("one", true), d("two", true)], "two"), "two")
  assert.equal(followedDecoder([d("one", true), d("two", false)], "two"), "one")
  assert.equal(followedDecoder([d("one", false)], "two"), null)

  const bus: BusView = { ...NO_BUS, connected: true, decoders: [d("one", false), d("two", true, 14_074_000)] }
  assert.equal(rigDial(bus), null)
  const now = following(bus, "two")
  assert.deepEqual(rigDial(now), { freqHz: 14_074_000, mode: "FT8" })
  assert.deepEqual(now.decoders?.map((o) => o.program), ["two", "one"])
  // The radio comes first, also when it has gone quiet.
  const rig = { freqHz: 14_025_000, mode: "CW", stale: false }
  assert.equal(rigDial(following({ ...bus, rig }, "two"))?.freqHz, 14_025_000)
  assert.equal(rigDial(following({ ...bus, rig: { ...rig, stale: true } }, "two")), null)
  assert.equal(following(bus, null), bus)
})

test("a station picked elsewhere fills only a line nobody started", () => {
  const line = nextLine({ freqHz: 14_025_000, mode: "CW", myRef: "" })
  const picked = { call: "K1ABC", app: "fathomcw", atMs: 1 }
  assert.equal(followPick(line, picked, ""), "K1ABC")
  assert.equal(followPick({ ...line, call: "k1abd" }, picked, "K1ABD"), "K1ABC")
  assert.equal(followPick({ ...line, call: "K1ABD" }, picked, ""), null)
  assert.equal(followPick({ ...line, call: "K1ABD", exchangeRcvd: "001" }, picked, "K1ABD"), null)
  assert.equal(followPick({ ...line, call: "K1ABC" }, picked, "K1ABC"), null)
})
