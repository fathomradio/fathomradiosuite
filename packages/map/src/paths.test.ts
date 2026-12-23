import assert from "node:assert/strict"
import { test } from "node:test"

import { DEFAULT_DISPLAY, parseDisplay } from "./display.ts"
import { trafficPaths } from "./paths.ts"
import { buildStationList, type MapObservation } from "./stations.ts"

const now = 1_000_000_000_000
const home = { lat: 41.5, lon: -73 }
const live = (label: string, locator: string | undefined, part: Partial<MapObservation> = {}): MapObservation => ({ sourceId: `${label}-${part.calling ?? ""}`, label, layer: "spots", observedAt: now, traffic: "conversation", ...(locator && { locator }), ...part })
const lines = (observations: MapObservation[], kinds: ("own" | "others" | "heard")[], options = {}) =>
  trafficPaths(buildStationList(observations, { home, now }), { home, kinds, ...options })

test("each kind of traffic has its line", () => {
  const all = [live("K1ABC", "FN31", { calling: "k1abd" }), live("K1ABD", "JO22"), live("W1AMXY", "EM12", { traffic: "own", calling: "N0CALL" })]
  assert.deepEqual(lines(all, ["own"]).map((p) => p.title), ["W1AMXY calls you"])
  const others = lines(all, ["others"])
  assert.deepEqual(others.map((p) => p.title), ["K1ABC calls k1abd"])
  assert.ok(others[0]!.from.lon < -70 && others[0]!.to.lon > 0)
  assert.deepEqual(lines(all, ["heard"]).map((p) => p.title).sort(), ["K1ABC, heard here", "K1ABD, heard here"])
  assert.deepEqual(lines(all, []), [])
})

test("a line needs a place at both ends", () => {
  const worked: MapObservation = { sourceId: "1", label: "K1ABD", layer: "worked", observedAt: now, locator: "JO22" }
  // The log is no place for today, and a call alone is none at all.
  assert.deepEqual(lines([live("K1ABC", "FN31", { calling: "K1ABD" }), worked], ["others"]), [])
  assert.deepEqual(lines([live("K1ABC", undefined, { calling: "K1ABD" }), live("K1ABD", "JO22")], ["others"]), [])
  assert.deepEqual(trafficPaths(buildStationList([live("K1ABC", "FN31")], { now }), { kinds: ["own", "heard"] }), [])
  assert.equal(lines([live("K1ABC", "FN31", { calling: "K1ABD" }), live("K1ABD", "JO22", { estimated: true })], ["others"])[0]!.estimated, true)
})

test("one line for each pair, the newest first and not too many", () => {
  const again = [live("K1ABC", "FN31", { sourceId: "a", observedAt: now - 60_000 }), live("K1ABC", "FN32", { sourceId: "b" })]
  const [one, ...none] = lines(again, ["heard"])
  assert.equal(none.length, 0)
  assert.ok(one!.from.lat > 42)
  assert.equal(lines(Array.from({ length: 50 }, (_, n) => live(`K${n}ABC`, "FN31")), ["heard"], { most: 10 }).length, 10)
})

test("line styles are kept, and damaged ones are the usual", () => {
  assert.equal(DEFAULT_DISPLAY.lines.others.on, false)
  const read = parseDisplay('{"lines":{"others":{"on":true,"dash":"dotted","moving":true},"heard":{"dash":"wavy","moving":1},"coast":{"moving":true}}}')
  assert.deepEqual([read.lines.others.on, read.lines.others.dash, read.lines.others.moving], [true, "dotted", true])
  assert.deepEqual([read.lines.heard.dash, read.lines.heard.moving], [DEFAULT_DISPLAY.lines.heard.dash, false])
  assert.equal("moving" in read.lines.coast, false)
})
