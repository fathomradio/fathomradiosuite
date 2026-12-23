import assert from "node:assert/strict"
import { test } from "node:test"
import { merge, readStations, saveStations, stationName, type Station } from "./stations.ts"

const at = (hz: number): Station => ({ hz, snrDb: 30, stereo: true, atCenter: false })

test("a new search replaces only what it covered", () => {
  const old = [at(98e6), at(100e6), at(100.4e6), at(103e6)]
  assert.deepEqual(merge(old, [at(100.2e6)], 99.5e6, 100.5e6).map(s => s.hz), [98e6, 100.2e6, 103e6])
  assert.deepEqual(merge([], [], 0, 1), [])
})

test("stations are kept, and damage is left out", () => {
  let text: string | null = null
  const store = { getItem: () => text, setItem: (_: string, v: string) => { text = v } }
  assert.deepEqual(readStations(store), [])
  saveStations([at(100e6)], store)
  assert.deepEqual(readStations(store), [at(100e6)])
  text = JSON.stringify([null, 4, { hz: "x" }, { hz: 9e5, snrDb: 12 }])
  assert.deepEqual(readStations(store), [{ hz: 9e5, snrDb: 12, stereo: false, atCenter: false }])
  text = "{"
  assert.deepEqual(readStations(store), [])
  saveStations([at(1)], { setItem: () => { throw Error("full") } })
})

test("names say the band", () => {
  assert.equal(stationName(100.1e6), "100.1 MHz")
  assert.equal(stationName(1_008_000), "1008 kHz")
})
