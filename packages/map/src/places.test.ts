import assert from "node:assert/strict"
import { test } from "node:test"

import { borders, countries, describeLocalTime, localTime, placeAt, states, timezoneBorders, timezones } from "./places.ts"

const at = (lat: number, lon: number) => placeAt({ lat, lon })!

test("a place has its country, state and clock", () => {
  const cases: [number, number, string | undefined, string | undefined, string][] = [
    [41.6, -72.7, "US", "US-CT", "America/New_York"],
    [39.0, -105.5, "US", "US-CO", "America/Denver"],
    [34.0, -111.5, "US", "US-AZ", "America/Phoenix"],
    [37.7, -97.3, "US", "US-KS", "America/Chicago"],
    [39.35, -101.7, "US", "US-KS", "America/Denver"],
    [41.1, -101.7, "US", "US-NE", "America/Denver"],
    [31.7, -105.9, "US", "US-TX", "America/Denver"],
    [30.7, -87.2, "US", "US-FL", "America/Chicago"],
    [35.96, -83.9, "US", "US-TN", "America/New_York"],
    [45.5, -122.6, "US", "US-OR", "America/Los_Angeles"],
    [50.45, -104.6, "CA", "CA-SK", "America/Regina"],
    [48.7, -56.0, "CA", "CA-NL", "America/St_Johns"],
    [-31.95, 116.0, "AU", "AU-WA", "Australia/Perth"],
    [32.3, -108.7, "US", "US-NM", "America/Denver"],
    [-28.0, 149.0, "AU", "AU-QLD", "Australia/Brisbane"],
    [21.4, -157.95, "US", "US-HI", "Pacific/Honolulu"],
    [65, -152, "US", "US-AK", "America/Anchorage"],
    [47.5, 8.0, "CH", undefined, "Europe/Zurich"],
    [51.5, 10.5, "DE", undefined, "Europe/Berlin"],
    [55.8, 38.5, "RU", undefined, "Europe/Moscow"],
    [28.0, 84.0, "NP", undefined, "Asia/Kathmandu"],
    [-23.7, 133.9, "AU", "AU-NT", "Australia/Darwin"],
  ]
  for (const [lat, lon, country, state, id] of cases) {
    const place = at(lat, lon)
    assert.deepEqual([place.country?.code, place.state?.code, place.zone.kind === "listed" && place.zone.id], [country, state, id], `${lat} ${lon}`)
  }
  assert.deepEqual([at(32.3, -64.8).zone, at(-31.7, 128.9).zone].map((z) => z.kind === "listed" && z.name), ["Bermuda", "Eucla"])
  // An island too small for the outlines, and the open sea.
  assert.deepEqual([at(32.3, -64.8).country, describeLocalTime(at(38.7, -27.2).zone, new Date(0)).includes("Azores")], [undefined, true])
  assert.deepEqual(at(0, -150).zone, { kind: "sea", offsetHours: -10 })
  assert.equal(placeAt({ lat: 91, lon: 0 }), undefined)
})

test("western Canada no longer changes its clocks", () => {
  // Whitehorse, Dawson Creek, Vancouver, Grande Prairie and Calgary.
  const places: [number, number, string][] = [[60.7, -135, "UTC−7"], [55.8, -120.3, "UTC−7"], [49.25, -123, "UTC−7"], [55.2, -118.8, "UTC−6"], [51, -114, "UTC−6"]]
  for (const [lat, lon, offset] of places) for (const day of ["2027-01-10", "2027-07-10"]) assert.equal(localTime(at(lat, lon).zone, new Date(`${day}T12:00Z`))?.offset, offset, `${lat} ${lon} ${day}`)
})

test("time zones have borders with each other and none along the coast", () => {
  assert.equal(timezones().length, 62)
  const lines = timezoneBorders()
  const near = (lat: number, lon: number, by: number) => lines.some((l) => l.some((p) => Math.abs(p.lat - lat) < by && Math.abs(p.lon - lon) < by))
  // Pacific and Mountain time in Idaho, and the coast of Portugal.
  assert.ok(near(45.4, -116.5, 1))
  assert.ok(!near(39, -10, 1.5))
  for (const { code, rings } of timezones()) {
    assert.ok(localTime({ kind: "listed", id: code, name: code }, new Date()), code)
    for (const ring of rings) for (let n = 0; n < ring.length; n++) {
      const [a, b] = [ring.at(n - 1)!, ring[n]!]
      assert.ok(Math.abs(a.lon - b.lon) <= 2.001 && Math.abs(a.lat - b.lat) <= 2.001, `${code} ${JSON.stringify([a, b])}`)
    }
  }
})

test("local time follows summer time and the date line", () => {
  const winter = new Date("2026-01-01T03:05:00Z")
  const zone = (id: string) => ({ kind: "listed" as const, id, name: id })
  assert.deepEqual(localTime(zone("America/New_York"), winter), { date: "2025-12-31", time: "22:05", day: "Wed", offsetMinutes: -300, offset: "UTC−5" })
  assert.equal(localTime(zone("America/New_York"), new Date("2026-07-01T12:00:00.900Z"))?.offset, "UTC−4")
  assert.equal(localTime(zone("Asia/Kathmandu"), winter)?.offset, "UTC+5:45")
  assert.equal(localTime(zone("Not/AZone"), winter), undefined)
  assert.equal(describeLocalTime({ kind: "sea", offsetHours: 12 }, winter), "Thu 2026-01-01 15:05, UTC+12, ship's time by longitude")
  assert.equal(describeLocalTime({ kind: "sea", offsetHours: 0 }, winter), "Thu 2026-01-01 03:05, UTC, ship's time by longitude")
})

test("the outlines are whole", () => {
  assert.equal(states().length, 73)
  assert.equal(new Set(states().map((s) => s.code)).size, 73)
  assert.ok(countries().length > 170)
  for (const region of [...states(), ...countries()]) {
    assert.ok(region.name && region.rings.length)
    for (const ring of region.rings) {
      assert.ok(ring.length >= 3, `${region.name} ${JSON.stringify(ring)}`)
      for (let n = 0; n < ring.length; n++) {
        const [a, b] = [ring.at(n - 1)!, ring[n]]
        // Arcs join: no jump between two neighbors.
        assert.ok(Math.abs(a.lon - b.lon) <= 2.001 && Math.abs(a.lat - b.lat) <= 2.001, `${region.name} ${JSON.stringify([a, b])}`)
      }
    }
  }
  assert.ok(borders("states").length > 100 && borders("countries").length > 200)
})
