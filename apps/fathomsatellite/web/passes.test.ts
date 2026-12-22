import assert from "node:assert/strict"
import { test } from "node:test"
import { clock, compass, DEFAULTS, describePass, findPass, mapItems, notice, parseSettings, passKey, skyPoint, span, upcoming, type Pass } from "./passes.ts"

const pass = (over: Partial<Pass> = {}): Pass => ({
  satellite: 25544, name: "ISS (ZARYA)", start: 1000, upAtStart: false, startAzimuth: 222, end: 1600, upAtEnd: false,
  endAzimuth: 59, peak: 1300, peakAzimuth: 140, peakElevation: 49, peakLat: 38, peakLon: -70, footprintKm: 2200,
  sky: [[1000, 222, 0], [1300, 140, 49], [1600, 59, 0]], track: [[20, -90], [38, -70], [50, -40]], ...over,
})

test("settings survive a round trip and bad ones fall back", () => {
  const mine = { ...DEFAULTS, grid: "FN31pr", hours: 12, favourites: [25544], localTime: true, downlinks: { 25544: 145_800_000 }, remindMin: 5 }
  assert.deepEqual(parseSettings(JSON.stringify(mine)), mine)
  for (const bad of [null, "", "nonsense", "[]", "null", "7"]) assert.deepEqual(parseSettings(bad), DEFAULTS)
  const odd = parseSettings('{"hours":1e9,"minPeak":"high","maskDeg":-5,"favourites":[1,"2",null],"onlyFavourites":1,"downlinks":{"1":5,"x":145800000,"2":"3"},"remindMin":999}')
  assert.deepEqual(odd, { ...DEFAULTS, favourites: [1] })
})

test("passes are kept to their last second and ordered by start", () => {
  const late = pass({ satellite: 1, start: 5000, end: 5600, peak: 5300 })
  const low = pass({ satellite: 2, peakElevation: 4 })
  assert.deepEqual(upcoming([late, low, pass()], 1599, 10, 24).map(p => p.satellite), [25544, 1])
  assert.deepEqual(upcoming([late, pass()], 1600, 10, 24).map(p => p.satellite), [1])
  assert.deepEqual(upcoming([late, pass()], 0, 0, 1).map(p => p.satellite), [25544])
})

test("the chosen pass is found again after a later search refines it", () => {
  const chosen = pass()
  const moved = pass({ peak: 1310, start: 990 })
  assert.equal(findPass([pass({ satellite: 1 }), pass({ peak: 6900 }), moved], chosen), moved)
  assert.equal(findPass([pass({ satellite: 1 }), pass({ peak: 6900 })], chosen), undefined)
  assert.equal(findPass([moved], null), undefined)
  assert.notEqual(passKey(pass()), passKey(pass({ satellite: 1 })))
})

test("times and directions read plainly", () => {
  assert.equal(clock(1222038931.4, false), "2008-09-21 23:15:31Z")
  assert.match(clock(1222038931, true), /^2008-09-2[12] \d\d:\d\d:31$/)
  assert.deepEqual([span(10), span(300), span(6660)], ["under a minute", "5 min", "1 h 51 min"])
  assert.deepEqual([compass(0), compass(222), compass(350)], ["N", "SW", "N"])
  assert.equal(describePass(pass(), 700, false),
    "ISS (ZARYA), rises in 5 min at 1970-01-01 00:16:40Z in the SW, peaks at 49 degrees, sets at 1970-01-01 00:26:40Z in the NE")
  assert.match(describePass(pass({ upAtEnd: true }), 1200, false), /up now.*still up when the search ends/)
})

test("each event is announced for one minute and in the order it happened", () => {
  const p = [pass()]
  assert.equal(notice(p, 699), "")
  assert.match(notice(p, 700), /rises in 5 minutes in the SW/)
  assert.equal(notice(p, 700), notice(p, 759))
  assert.equal(notice(p, 760), "")
  assert.match(notice(p, 1000), /is rising/)
  assert.match(notice(p, 1600), /has set/)
  // A search that starts or ends inside a pass knows no rise or set.
  assert.equal(notice([pass({ upAtStart: true, upAtEnd: true })], 1000), "")
  const two = notice([pass({ name: "B", start: 1010 }), pass({ name: "A" })], 1020)
  assert.ok(two.indexOf("A is") < two.indexOf("B is"))
})

test("the sky chart has north up and the zenith in the middle", () => {
  const near = (a: [number, number], b: [number, number]) => a.forEach((v, i) => assert.ok(Math.abs(v - b[i]!) < 1e-9))
  near(skyPoint(0, 0), [0, -1])
  near(skyPoint(90, 0), [1, 0])
  near(skyPoint(180, 45), [0, 0.5])
  near(skyPoint(123, 90), [0, 0])
  near(skyPoint(90, -3), [1, 0])
})

test("map items are marked as predictions", () => {
  const at = { utc: 1200, azimuth: 1, elevation: 2, rangeKm: 3, rangeRateKmS: 4, altitudeKm: 5, lat: 6, lon: 7, footprintKm: 8, speedKmS: 9, heading: 10, groundKm: 11 }
  const items = mapItems(pass(), [{ id: 25544, name: "ISS (ZARYA)", at }])
  assert.equal(items.length, 2)
  assert.ok(items.every(i => i.predicted && i.layer === "satellite"))
  assert.notEqual(items[0]!.sourceId, items[1]!.sourceId)
  assert.equal(items[1]!.path!.length, 3)
  assert.deepEqual(mapItems(undefined, []), [])
})
