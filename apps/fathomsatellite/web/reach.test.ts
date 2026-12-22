import assert from "node:assert/strict"
import { test } from "node:test"
import type { Pass } from "./passes.ts"
import { candidates, incomplete, reach } from "./reach.ts"
import { ANY, bySatellite, corrected, firstChoice, fits, toneIn, type Transmitter } from "./transmitters.ts"

const M = 1e6
const t = (satellite: number, down: [number, number] | null, up: [number, number] | null, over: Partial<Transmitter> = {}): Transmitter => ({
  satellite, description: "", kind: "fm", mode: "FM", downlink: down && [down[0] * M, down[1] * M], uplink: up && [up[0] * M, up[1] * M],
  uplinkMode: null, inverting: false, baud: null, amateur: true, unconfirmed: false, updated: "", ...over,
})
const pass = (satellite: number, start: number, end: number): Pass => ({ satellite, start, end, name: `S${satellite}`, byEye: [], sky: [], track: [] } as unknown as Pass)
const rig = { ...ANY, receive: "144-148, 420-450", transmit: "144-148" }

test("working needs both ways through one transmitter", () => {
  const two: [number, number][] = [[144 * M, 148 * M]]
  const both: [number, number][] = [[144 * M, 148 * M], [420 * M, 450 * M]]
  assert.equal(reach([t(1, [435, 435], [145.9, 145.9])], both, two), "work")
  // It is heard on one and sent to on another that is not heard.
  assert.equal(reach([t(1, [435, 435], null), t(1, [2400, 2400], [145.9, 145.9])], both, two), "hear")
  assert.equal(reach([t(1, [435, 435], [1265, 1265])], both, two), "hear")
  assert.equal(reach([t(1, [2400, 2400], [145.9, 145.9])], both, two), "none")
  // A passband that reaches into the range counts.
  assert.equal(reach([t(1, [449.9, 451], null)], both, two), "hear")
  assert.deepEqual([reach(undefined, both, two), reach([t(1, null, null)], both, two), reach([t(1, [435, 435], null)], [], two)], ["unknown", "unknown", "unknown"])
})

test("only passes within the hour or with five minutes left are offered", () => {
  const sent = bySatellite([t(1, [435, 435], [145.9, 145.9]), t(2, [145.8, 145.8], null)])
  const found = candidates([pass(1, 900, 1300), pass(2, 900, 1299), pass(2, 4600, 5000), pass(1, 4601, 5000), pass(3, 1000, 2000)], 1000, sent, rig)
  assert.deepEqual(found.map(c => [c.pass.satellite, c.pass.start, c.reach]), [[1, 900, "work"], [2, 4600, "hear"], [3, 1000, "unknown"]])
  assert.deepEqual(incomplete(found, rig), ["One satellite has no published downlink."])
  assert.deepEqual(incomplete(found, ANY).length, 2)
  assert.match(incomplete(found, { ...rig, transmit: "2 m" })[0]!, /cannot be read/)
  assert.deepEqual(candidates([pass(1, 900, 1300)], 1000, sent, ANY).map(c => c.reach), ["unknown"])
})

test("the first choice is confirmed, heard and, if it can be, worked", () => {
  const list = [t(1, [435.1, 435.1], null, { unconfirmed: true }), t(1, [2400, 2400], null), t(1, [145.8, 145.8], null, { kind: "sstv" }), t(1, [435.3, 435.3], [145.9, 145.9])]
  assert.equal(firstChoice(list, rig), list[3])
  assert.equal(firstChoice(list, { ...rig, transmit: "" }), list[2])
  assert.equal(firstChoice(list, ANY), list[1])
  assert.equal(firstChoice(list, { ...rig, kind: "sstv" }), list[2])
  assert.equal(firstChoice([list[0]!], ANY), undefined)
  assert.equal(firstChoice(list, { ...ANY, receive: "50-54" }), undefined)
})

test("what the transmitter covers matters when an uplink is wanted", () => {
  const far = t(1, [435, 435], [1265, 1265])
  assert.deepEqual([fits(far, rig), fits(far, { ...rig, uplink: true }), fits(far, { ...rig, uplink: true, transmit: "" })], [true, false, true])
})

test("a receding satellite is heard low and needs a high uplink", () => {
  // 7 km/s is 23.35 parts in a million.
  assert.equal(corrected([435 * M, 435 * M], 7, "down"), "434.9898 MHz")
  assert.equal(corrected([145.9 * M, 145.95 * M], 7, "up"), "145.9034 to 145.9534 MHz")
  assert.equal(corrected([435 * M, 435 * M], -7, "down"), "435.0102 MHz")
})

test("a tone is read only where it is named", () => {
  assert.deepEqual(["FM Repeater CTCSS 67.0 Hz", "Mode V/U FM (tone 141.3)", "67Hz tone", "PL 88.5"].map(toneIn), [67, 141.3, 67, 88.5])
  assert.deepEqual(["Playback 145.825 MHz", "Tone 145.825 MHz", "GMSK 9600", "FM 67", "CTCSS 1750"].map(toneIn), [undefined, undefined, undefined, undefined, undefined])
})
