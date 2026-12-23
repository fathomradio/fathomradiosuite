import assert from "node:assert/strict"
import { test } from "node:test"

import { direction, hearStation, homeOf, NONE, observation, placeFacts, readStations, recent, saveStations, summary, telemetryFacts, wayText, weatherFacts, type Place, type Station } from "./stations.ts"

const place: Place = {
  heard_ms: 1000, lat: 41.5, lon: -73, precision_km: 0.00926, blurred: false, course_deg: 88, speed_knots: 36, altitude_m: 376.12, range_km: null,
  symbol: "/>", symbol_name: "Car", comment: "on the road", track: [[41.4, -73.1]],
}
const station: Station = {
  name: "K1ABC", what: "station", reported_by: null, gateway: null, first_heard_ms: 1000, last_heard_ms: 5000, reports: 2, copies: 1, path: ["N0CALL-3*", "WIDE2-1"], place, status: "on the air", weather: null, telemetry: null,
}

test("a report replaces the last one, and one taken down goes", () => {
  let all = hearStation(NONE, { type: "station", key: "K1ABC", station })
  all = hearStation(all, { type: "station", key: "K1ABD", station: { ...station, name: "K1ABD" } })
  all = hearStation(all, { type: "station", key: "K1ABC", station: { ...station, reports: 3 } })
  assert.deepEqual([...all.keys()], ["K1ABD", "K1ABC"])
  assert.equal(all.get("K1ABC")!.reports, 3)
  all = hearStation(all, { type: "station", key: "K1ABC", station: null })
  assert.deepEqual([...all.keys()], ["K1ABD"])
  for (let i = 0; i < 1005; i++) all = hearStation(all, { type: "station", key: `IT${i}`, station })
  assert.equal(all.size, 1000)
})

test("old ones are left out by the last packet, and the map tells the age of the position", () => {
  const all = hearStation(NONE, { type: "station", key: "K1ABC", station })
  assert.equal(recent(all, 15, 5000 + 15 * 60_000).length, 1)
  assert.equal(recent(all, 15, 5001 + 15 * 60_000).length, 0)
  assert.equal(recent(all, 0, 1e12).length, 1)
  const o = observation("K1ABC", station)
  assert.equal(o.observedAt, 1000)
  assert.deepEqual(o.path, [{ lat: 41.4, lon: -73.1 }, { lat: 41.5, lon: -73 }])
  const nowhere = observation("K1ABC", { ...station, place: null })
  assert.equal(nowhere.position, undefined)
})

test("the facts are in the chosen units", () => {
  assert.deepEqual(placeFacts(place, "metric"), [["Position", "41.50000, -73.00000 ±9 m"], ["Moving", "67 km/h toward 88° E"], ["Altitude", "376 m"]])
  assert.deepEqual(placeFacts(place, "imperial"), [["Position", "41.50000, -73.00000 ±30 ft"], ["Moving", "41 mph toward 88° E"], ["Altitude", "1234 ft"]])
  const blurred = placeFacts({ ...place, blurred: true, precision_km: 0.926, speed_knots: null, altitude_m: null, range_km: 12.7 }, "metric")
  assert.deepEqual(blurred, [["Position", "41.50000, -73.00000 ±926 m, blurred by the sender"], ["Radio range", "13 km"]])
  const weather = {
    heard_ms: 0, wind_from_deg: 220, wind_ms: 2.058, gust_ms: null, temperature_c: -21.67, rain_hour_mm: 0, rain_day_mm: null, rain_since_midnight_mm: 0.508,
    snow_day_mm: null, humidity_percent: 100, pressure_hpa: 990, sunlight_wm2: null, equipment: "",
  }
  assert.deepEqual(weatherFacts(weather, "metric"), [["Temperature", "-21.7 °C"], ["Wind", "2.1 m/s from 220° SW"], ["Humidity", "100%"], ["Pressure", "990.0 hPa"], ["Rain, last hour", "0 mm"], ["Rain since midnight", "0.5 mm"]])
  assert.equal(weatherFacts(weather, "imperial")[0]![1], "-7 °F")
  assert.equal(weatherFacts(weather, "imperial")[3]![1], "29.23 inHg")
  assert.deepEqual(telemetryFacts({ heard_ms: 0, sequence: "1", readings: [{ name: "Battery", value: 13.2004, unit: "V" }], switches: [{ name: "Door", label: "open", on: false }, { name: "B2", label: "", on: true }] }), [["Battery", "13.2 V"], ["Door", "not open"], ["B2", "1"]])
  assert.deepEqual([direction(360), direction(349), direction(11)], ["360° N", "349° N", "11° N"])
})

test("the line under a name says what it is and who said so", () => {
  assert.equal(summary(station), "Car · on the road")
  assert.equal(summary({ ...station, what: "object", reported_by: "K1ABD", gateway: "N0CALL", place: { ...place, symbol_name: null, comment: "" } }), "object · reported by K1ABD · through N0CALL · on the air")
  assert.equal(homeOf("FN31")?.lat, 41.5)
  assert.equal(homeOf("nowhere"), undefined)
})

test("what was heard in the last day is there again, and counts go on", () => {
  let text = ""
  const store = { getItem: () => text, setItem: (_: string, v: string) => void (text = v) }
  const old = { ...station, name: "K1ABD", last_heard_ms: 5000 - 24 * 3_600_000 }
  let all = hearStation(NONE, { type: "station", key: "K1ABD", station: old })
  all = hearStation(all, { type: "station", key: "K1ABC", station })
  all = hearStation(all, { type: "station", key: "N0CALL", station: { ...station, name: "N0CALL" } }, true)
  saveStations(all, 5000, store)
  all = readStations(5001, store)
  assert.deepEqual([...all.keys()], ["K1ABC"], "neither the old one nor the one of a recording")
  // The program begins to count again. Its first packet has no position.
  const again = { ...station, first_heard_ms: 9000, last_heard_ms: 9000, reports: 1, copies: 0, place: null, status: null }
  all = hearStation(all, { type: "station", key: "K1ABC", station: again })
  let s = all.get("K1ABC")!
  assert.deepEqual([s.reports, s.copies, s.first_heard_ms, s.status, s.place?.lat], [3, 1, 1000, "on the air", 41.5])
  all = hearStation(all, { type: "station", key: "K1ABC", station: { ...again, reports: 2, place: { ...place, lat: 41.6, track: [] } } })
  s = all.get("K1ABC")!
  assert.equal(s.reports, 4, "the earlier ones count once")
  assert.deepEqual(s.place!.track, [[41.4, -73.1], [41.5, -73]])
  for (const damaged of ["[", "{}", '[["K1ABC",null],["x",{"name":1}],[1,2],3]']) {
    text = damaged
    assert.equal(readStations(5001, store).size, 0)
  }
})

test("the way names only those who repeated it", () => {
  assert.equal(wayText(station.path), "Repeated by N0CALL-3")
  assert.equal(wayText(["WIDE1-1"]), "Heard directly")
})
