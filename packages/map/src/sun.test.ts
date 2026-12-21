import assert from "node:assert/strict"
import { test } from "node:test"

import { solarElevation, type LatLon } from "./geo.ts"
import {
  DEFAULT_GREYLINE_BAND,
  SUN_LEVELS,
  greylineWindows,
  sunPhase,
  sunTimes,
  sunTimesForDays,
  describeCrossing,
  describeWindow,
  formatUtcTime,
} from "./sun.ts"

const MINUTE = 60_000

/** `actual` within `minutes` of the UTC time `iso`. */
const near = (actual: Date | undefined, iso: string, minutes: number, message: string) => {
  assert.ok(actual, `${message}: missing`)
  const diff = Math.abs(actual.getTime() - Date.parse(iso)) / MINUTE
  assert.ok(diff <= minutes, `${message}: ${actual.toISOString()} is ${diff.toFixed(1)} min from ${iso}`)
}

const MID_NORTH: LatLon = { lat: 51.5074, lon: -0.1278 }
const EQUATOR: LatLon = { lat: 0, lon: 0 }
const FAR_EAST_SOUTH: LatLon = { lat: -33.87, lon: 151.21 }
const ARCTIC: LatLon = { lat: 69.65, lon: 18.96 }
const HIGH_ARCTIC: LatLon = { lat: 78.22, lon: 15.65 }
const SOUTH_POLE: LatLon = { lat: -90, lon: 0 }

test("sunrise and sunset match published times at the solstices and an equinox", () => {
  // Published almanac times, rounded to the minute.
  const june = sunTimes(MID_NORTH, new Date("2026-06-21T00:00:00Z"))
  near(june.sunrise.rise, "2026-06-21T03:43:00Z", 3, "51.5°N June sunrise")
  near(june.sunrise.set, "2026-06-21T20:21:00Z", 3, "51.5°N June sunset")

  const december = sunTimes(MID_NORTH, new Date("2026-12-21T00:00:00Z"))
  near(december.sunrise.rise, "2026-12-21T08:04:00Z", 3, "51.5°N December sunrise")
  near(december.sunrise.set, "2026-12-21T15:53:00Z", 3, "51.5°N December sunset")

  // On the equator at the equinox the day is about 12 h 7 min, centred on
  // noon shifted by the equation of time.
  const march = sunTimes(EQUATOR, new Date("2026-03-20T00:00:00Z"))
  near(march.noon, "2026-03-20T12:07:30Z", 2, "equator noon")
  near(march.sunrise.rise, "2026-03-20T06:04:00Z", 3, "equator sunrise")
  near(march.sunrise.set, "2026-03-20T18:11:00Z", 3, "equator sunset")
  assert.ok(march.noonElevation > 89, `${march.noonElevation}`)
})

test("a far-east longitude keeps its local day, so sunrise is on the previous UTC date", () => {
  const t = sunTimes(FAR_EAST_SOUTH, new Date("2026-12-21T00:00:00Z"))
  near(t.sunrise.rise, "2026-12-20T18:41:00Z", 3, "33.9°S 151.2°E sunrise")
  near(t.sunrise.set, "2026-12-21T09:05:00Z", 3, "33.9°S 151.2°E sunset")
})

test("twilight levels nest around sunrise and sunset", () => {
  const t = sunTimes(MID_NORTH, new Date("2026-03-20T00:00:00Z"))
  const order = [
    t.astronomical.rise,
    t.nautical.rise,
    t.civil.rise,
    t.sunrise.rise,
    t.noon,
    t.sunrise.set,
    t.civil.set,
    t.nautical.set,
    t.astronomical.set,
  ].map((d) => d!.getTime())
  for (let i = 1; i < order.length; i++) assert.ok(order[i - 1] < order[i], `event ${i} is out of order`)
  for (const level of ["sunrise", "civil", "nautical", "astronomical"] as const) {
    const crossing = t[level]
    assert.equal(crossing.state, "crosses")
    assert.equal(crossing.elevation, SUN_LEVELS[level])
    for (const when of [crossing.rise!, crossing.set!]) {
      const e = solarElevation(MID_NORTH, when)
      assert.ok(Math.abs(e - SUN_LEVELS[level]) < 0.01, `${level} at ${when.toISOString()}: ${e}`)
    }
  }
})

test("polar day and polar night are reported instead of times", () => {
  const midsummer = sunTimes(ARCTIC, new Date("2026-06-21T00:00:00Z"))
  assert.equal(midsummer.sunrise.state, "above")
  assert.equal(midsummer.sunrise.rise, undefined)
  assert.equal(midsummer.sunrise.set, undefined)

  // The sun stays below the horizon but reaches civil twilight at noon.
  const midwinter = sunTimes(ARCTIC, new Date("2026-12-21T00:00:00Z"))
  assert.equal(midwinter.sunrise.state, "below")
  assert.equal(midwinter.civil.state, "crosses")
  assert.ok(midwinter.noonElevation < -2 && midwinter.noonElevation > -4, `${midwinter.noonElevation}`)

  // Further north there is no civil twilight at all, only nautical.
  const deep = sunTimes(HIGH_ARCTIC, new Date("2026-12-21T00:00:00Z"))
  assert.equal(deep.sunrise.state, "below")
  assert.equal(deep.civil.state, "below")
  assert.equal(deep.nautical.state, "crosses")

  const poleSummer = sunTimes(SOUTH_POLE, new Date("2026-12-21T00:00:00Z"))
  assert.equal(poleSummer.sunrise.state, "above")
  const poleWinter = sunTimes(SOUTH_POLE, new Date("2026-06-21T00:00:00Z"))
  for (const level of ["sunrise", "civil", "nautical", "astronomical"] as const) {
    assert.equal(poleWinter[level].state, "below", level)
  }
})

test("the first sunrise after polar night has a rise and a set close to noon", () => {
  const days = sunTimesForDays(ARCTIC, new Date("2027-01-10T00:00:00Z"), 10)
  assert.equal(days.length, 10)
  const first = days.findIndex((d) => d.sunrise.state === "crosses")
  assert.ok(first > 0, "the sun is still down on the first day")
  const day = days[first]
  assert.ok(day.sunrise.rise! < day.noon && day.noon < day.sunrise.set!)
  assert.ok(day.sunrise.set!.getTime() - day.sunrise.rise!.getTime() < 3 * 60 * MINUTE)
})

test("invalid input is refused", () => {
  assert.throws(() => sunTimes({ lat: 91, lon: 0 }, new Date()), RangeError)
  assert.throws(() => sunTimes(EQUATOR, new Date(Number.NaN)), RangeError)
  assert.throws(() => greylineWindows(EQUATOR, EQUATOR, new Date(), { band: { min: 0, max: -6 } }), RangeError)
})

test("antipodes on the equator share the greyline at sunrise and sunset", () => {
  const a: LatLon = { lat: 0, lon: 0 }
  const b: LatLon = { lat: 0, lon: 180 }
  const start = new Date("2026-03-20T00:00:00Z")
  const windows = greylineWindows(a, b, start, { days: 1 })
  assert.equal(windows.length, 2)
  const [morning, evening] = windows
  // Sunrise at 0° is sunset at 180°.
  assert.equal(morning.fromPhase, "dawn")
  assert.equal(morning.toPhase, "dusk")
  assert.equal(evening.fromPhase, "dusk")
  assert.equal(evening.toPhase, "dawn")
  // With ±6° the overlap is the time either end is within 6° of the horizon:
  // about 24 minutes on each side of the equinox sunrise at 0°.
  near(morning.start, "2026-03-20T05:43:00Z", 3, "morning window opens")
  near(morning.end, "2026-03-20T06:31:00Z", 3, "morning window closes")
  near(evening.start, "2026-03-20T17:43:00Z", 3, "evening window opens")
  near(evening.end, "2026-03-20T18:31:00Z", 3, "evening window closes")
  checkAgainstTerminator(a, b, windows)
})

test("windows agree with the sun's elevation at both ends for mid-latitude paths", () => {
  const paths: [LatLon, LatLon][] = [
    [MID_NORTH, FAR_EAST_SOUTH],
    [{ lat: 41.5, lon: -72.5 }, { lat: 35.7, lon: 139.7 }],
    [EQUATOR, MID_NORTH],
  ]
  for (const [a, b] of paths) {
    const windows = greylineWindows(a, b, new Date("2026-12-01T00:00:00Z"), { days: 7 })
    checkAgainstTerminator(a, b, windows)
  }
})

test("a place that never reaches the band has no windows until the band is widened", () => {
  const start = new Date("2026-12-21T00:00:00Z")
  assert.deepEqual(greylineWindows(HIGH_ARCTIC, MID_NORTH, start, { days: 2 }), [])
  const wide = greylineWindows(HIGH_ARCTIC, MID_NORTH, start, { days: 2, band: { min: -18, max: 6 } })
  assert.ok(wide.length > 0)
  checkAgainstTerminator(HIGH_ARCTIC, MID_NORTH, wide, { min: -18, max: 6 })
})

test("a window open at the start or end of the search is marked", () => {
  const a: LatLon = { lat: 0, lon: 0 }
  const b: LatLon = { lat: 0, lon: 180 }
  const windows = greylineWindows(a, b, new Date("2026-03-20T05:59:00Z"), { days: 1 / 24 / 60 })
  assert.equal(windows.length, 1)
  assert.equal(windows[0].openAtStart, true)
  assert.equal(windows[0].openAtEnd, true)
  assert.equal(sunPhase(a, new Date("2026-03-20T06:00:00Z")), "dawn")
  assert.equal(sunPhase(b, new Date("2026-03-20T06:00:00Z")), "dusk")
})

function checkAgainstTerminator(
  a: LatLon,
  b: LatLon,
  windows: readonly { start: Date; end: Date; openAtStart: boolean; openAtEnd: boolean }[],
  band = DEFAULT_GREYLINE_BAND,
) {
  const inside = (p: LatLon, t: number) => {
    const e = solarElevation(p, new Date(t))
    return e >= band.min && e <= band.max
  }
  for (let i = 0; i < windows.length; i++) {
    const w = windows[i]
    const s = w.start.getTime()
    const e = w.end.getTime()
    assert.ok(s < e, "a window has length")
    if (i > 0) assert.ok(windows[i - 1].end.getTime() < s, "windows are ordered and separate")
    for (const t of [s, (s + e) / 2, e]) {
      assert.ok(inside(a, t) && inside(b, t), `both ends are in the band at ${new Date(t).toISOString()}`)
    }
    if (!w.openAtStart) {
      const t = s - 5_000
      assert.ok(!(inside(a, t) && inside(b, t)), `the window is closed just before ${w.start.toISOString()}`)
    }
    if (!w.openAtEnd) {
      const t = e + 5_000
      assert.ok(!(inside(a, t) && inside(b, t)), `the window is closed just after ${w.end.toISOString()}`)
    }
  }
}

test("times are described as UTC text, with the date when it changes", () => {
  const day = new Date("2026-12-21T00:00:00Z")
  const t = sunTimes(FAR_EAST_SOUTH, day)
  assert.match(describeCrossing(t.sunrise, "sunrise", day), /^2026-12-20 18:\d\d UTC – 09:\d\d UTC$/)
  const polar = sunTimes(ARCTIC, day)
  assert.equal(describeCrossing(polar.sunrise, "sunrise", day), "Sun down all day")
  assert.equal(describeCrossing({ elevation: -18, state: "above" }, "astronomical"), "Sun stays above this level")
  assert.equal(formatUtcTime(new Date("2026-12-21T05:07:59Z"), day), "05:07 UTC")
  const [w] = greylineWindows({ lat: 0, lon: 0 }, { lat: 0, lon: 180 }, new Date("2026-03-20T00:00:00Z"))
  assert.match(describeWindow(w), /^05:4\d UTC – 06:3\d UTC: dawn here, dusk there$/)
})
