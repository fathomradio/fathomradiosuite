import assert from "node:assert/strict"
import { test } from "node:test"

import { giftRegions, giftsAt, giftText, inSeason, readGifts, route, saveGifts, waitText } from "./gifts.ts"

test("every country is visited once, at the midnight of the sun, from the date line westward", () => {
  const stops = route(2026)
  assert.equal(new Set(stops.map((s) => s.region)).size, stops.length)
  assert.ok(stops.length > 150 && !stops.some((s) => s.region.name === "Antarctica"))
  assert.ok(stops.every((s, n) => !n || s.ms >= stops[n - 1]!.ms))
  assert.ok(stops[0]!.ms >= Date.parse("2026-12-24T12:00:00Z") && stops.at(-1)!.ms <= Date.parse("2026-12-25T12:00:00Z"))
  // New Zealand is an early one, and Canada a late one.
  const place = (name: string) => stops.findIndex((s) => s.region.name === name)
  assert.ok(place("New Zealand") >= 0 && place("New Zealand") < 5 && place("Canada") > stops.length - 10)
})

test("it waits, moves and ends", () => {
  const before = giftsAt(Date.parse("2026-12-20T00:00:00Z"))
  assert.deepEqual([before.at, before.done.length], [null, 0])
  assert.match(giftText(before, Date.parse("2026-12-20T00:00:00Z")), /leaves in 4 days/)
  const now = Date.parse("2026-12-24T22:30:00Z")
  const under = giftsAt(now)
  // Midnight of the sun is at 22.5 degrees east.
  assert.ok(under.done.at(-1)!.at.lon >= 22.5 && under.next!.at.lon < 22.5 && under.at)
  assert.ok(giftText(under, now).includes(`Next: ${under.next!.region.name}`))
  assert.deepEqual([giftRegions(under).length, giftRegions(under).at(-1)!.title], [under.done.length + 2, "The sleigh"])
  const after = giftsAt(Date.parse("2026-12-26T00:00:00Z"))
  assert.deepEqual([after.at, after.next, giftRegions(after).length], [null, null, route(2026).length])
  assert.match(giftText(after, Date.parse("2026-12-26T00:00:00Z")), /Happy holidays/)
  assert.deepEqual([waitText(59_000), waitText(3_900_000), waitText(3 * 86_400_000)], ["1 min", "1 h 5 min", "3 days"])
})

test("it is off until asked for, and only in December", () => {
  let kept: string | null = null
  const store = { getItem: () => kept, setItem: (_: string, v: string) => { kept = v } }
  assert.equal(readGifts(store), false)
  saveGifts(true, store)
  assert.equal(readGifts(store), true)
  assert.deepEqual(["2026-11-30T23:59:00Z", "2026-12-01T00:00:00Z", "2027-01-01T00:00:00Z"].map((d) => inSeason(Date.parse(d))), [false, true, false])
})
