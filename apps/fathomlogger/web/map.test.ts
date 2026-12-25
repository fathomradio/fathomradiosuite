import { test } from "node:test"
import assert from "node:assert/strict"
import { previewBackend } from "./preview.ts"
import { nextLine } from "./entry.ts"
import { FROM_LOG, FROM_LOOKUP, logMap } from "./map.ts"
import { spotKey } from "./bus.ts"

const now = Date.UTC(2026, 11, 17, 19, 44)

test("map uses only reported grids and keeps unknown spots selectable", async () => {
  const backend = previewBackend(() => new Date(now))
  await backend.setBusSpots(true)
  const spots = (await backend.busView()).spots
  const { rows } = logMap([], spots, [], "FN31", now)
  assert.equal(rows.length, spots.length)
  assert.equal(rows[0].location.kind, "area")
  assert.equal(rows[0].distanceKm, 0)
  assert.equal(rows[0].observation.sourceId, spotKey(spots[1]))
  assert.equal(rows.at(-1)!.location.kind, "unknown")
  assert.equal(rows.at(-1)!.distanceKm, undefined)
  assert.equal(logMap([], spots, [], null, now).rows[0].distanceKm, undefined)
  assert.equal((await backend.search("")).length, 0)
})

test("a spot without a grid is placed by the log's, and says so", async () => {
  const backend = previewBackend(() => new Date(now))
  await backend.setBusSpots(true)
  const spots = (await backend.busView()).spots
  const placed = { ...spots[0], grid: null, logGrid: "FN31" }
  const [row] = logMap([], [placed], [], "FN31", now).rows
  assert.equal(row.location.kind, "area")
  assert.equal(row.observation.estimated, true)
  assert.equal(row.observation.source, [placed.reporter, FROM_LOG, ...placed.activations.map((a) => a.reference ?? a.program)].join(", "))
  const own = logMap([], [{ ...placed, grid: "FN42" }], [], "FN31", now).rows[0]
  assert.equal(own.observation.locator, "FN42")
  assert.equal(own.observation.source, "fathomcw, US-9998")
})

test("a lookup places a spot only when nothing better does, and says so", async () => {
  const backend = previewBackend(() => new Date(now))
  await backend.setBusSpots(true)
  const spot = { ...(await backend.busView()).spots[0], activations: [], grid: null, logGrid: null, lookupGrid: "FN32" }
  const place = (over: Partial<typeof spot> | object) => {
    const { locator, estimated, source } = logMap([], [{ ...spot, ...over }], [], "FN31", now).rows[0].observation
    return [locator, estimated, source]
  }
  assert.deepEqual(place({}), ["FN32", true, `${spot.reporter}, ${FROM_LOOKUP}`])
  assert.deepEqual(place({ logGrid: "FN31" }), ["FN31", true, `${spot.reporter}, ${FROM_LOG}`])
  assert.deepEqual(place({ grid: "FN42" }), ["FN42", undefined, spot.reporter])
})

test("the same call keeps its contact and spot separate with the chosen QSL sources", async () => {
  const backend = previewBackend(() => new Date(now))
  await backend.setBusSpots(true)
  const spots = (await backend.busView()).spots
  await backend.log({ ...nextLine({ mode: "CW", freqHz: 7024000, myRef: "" }), call: spots[1].call }, false)
  const [saved] = await backend.search("")
  const contact = { ...saved, grid: "FN31", confirmations: ["lotw" as const] }
  const { rows } = logMap([contact], spots, ["lotw"], null, now)
  assert.equal(rows.length, 7)
  const confirmed = rows.find(row => row.observation.layer === "confirmed")!
  assert.equal(confirmed.observedAt, now)
  assert.equal(confirmed.observation.sourceId, String(saved.id))
  assert.equal(logMap([contact], [], ["card"], null, now).rows[0].observation.layer, "worked")
})

test("a summit lies over a park, and worked or tuned spots look different", async () => {
  const backend = previewBackend(() => new Date(now))
  await backend.setBusSpots(true)
  const [park, plain] = (await backend.busView()).spots
  const summit = { ...plain, call: "K1AMXT", dupe: true, activations: [{ program: "SOTA" as const, reference: "W1/XX-001", name: null, status: "today" as const }] }
  const { rows } = logMap([], [park, plain, summit], [], null, now, null, (s) => s.call === park.call)
  const of = (call: string) => rows.find((r) => r.observation.label === call)!.observation
  assert.deepEqual([of(park.call).rank, of(plain.call).rank, of("K1AMXT").rank], [2, 1, 3])
  assert.ok(of(park.call).style?.ring && !of(plain.call).style?.ring)
  assert.deepEqual([of("K1AMXT").style?.hollow, of(plain.call).style?.hollow], [true, undefined])
})
