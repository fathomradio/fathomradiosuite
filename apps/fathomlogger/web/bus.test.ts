import assert from "node:assert/strict"
import { test } from "node:test"

import { dotLabel, dotState, moveSpot, newDrafts, newGrid, spotKey, NO_BUS, rigDial, type BusView } from "./bus.ts"

const live: BusView = {
  ...NO_BUS,
  connected: true,
  peers: ["fathomcw", "fathomdigital"],
  owner: "fathomcw",
  rig: { freqHz: 14_025_000, mode: "cw", stale: false },
}

test("dots are muted without the station, ink when present, ringed for the owner", () => {
  assert.equal(dotState(NO_BUS, "fathomcw"), "absent")
  assert.equal(dotState({ ...live, connected: false }, "fathomcw"), "absent")
  assert.equal(dotState(live, "fathomcw"), "owner")
  assert.equal(dotState(live, "fathomdigital"), "present")
  assert.equal(dotState(live, "fathommodem"), "absent")
  assert.equal(dotLabel("FathomCW", "owner"), "FathomCW: on the bus, owns the radio")
  assert.equal(dotLabel("WSJT-X", "absent"), "WSJT-X: absent")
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
