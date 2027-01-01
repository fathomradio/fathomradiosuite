import assert from "node:assert/strict"
import { test } from "node:test"
import { FAX_STATIONS } from "./faxes.ts"
import { coming, dialOf, follow, FRESH, isChart, LATE_MS, onAir, sender, sunspots, way, ways, type Follow, type Now } from "./faxplan.ts"

const FN31 = { lat: 41.5, lon: -73 }
const boston = FAX_STATIONS.find((s) => s.call === "NMF")!
const at = (hhmm: string) => Date.parse(`2026-12-24T${hhmm}:00Z`)

test("the list holds what it should, each chart once a day", () => {
  const all = coming(at("12:00"))
  assert.equal(new Set(all.map((c) => c.id)).size, all.length)
  assert.ok(all.every((c, n) => c.startMs >= (all[n - 1]?.startMs ?? at("12:00")) && c.startMs < at("12:00") + 86_400_000 && c.title.length > 3))
  for (const s of FAX_STATIONS) {
    assert.ok(s.charts.trim().split("\n").every((l) => /^([01]\d|2[0-3])[0-5]\d \S/.test(l)), s.call)
    assert.ok(s.khz.length >= 3 && s.khz.every(([khz]) => khz > 2000 && khz < 26_000), s.call)
  }
  assert.ok(isChart("NMF 0233") && !isChart("NMF 0234") && !isChart(7))
})

test("a frequency is only used at its times, also over midnight", () => {
  assert.deepEqual(onAir(boston, at("03:00")), [4235e3, 6340.5e3, 9110e3])
  assert.deepEqual(onAir(boston, at("15:00")), [6340.5e3, 9110e3, 12750e3])
  const wiluna = FAX_STATIONS.find((s) => s.call === "VMW")!
  assert.ok(onAir(wiluna, at("23:00")).includes(18060e3) && onAir(wiluna, at("02:00")).includes(18060e3) && !onAir(wiluna, at("12:00")).includes(18060e3))
})

test("low ones carry at night and high ones by day", () => {
  const tokyo = FAX_STATIONS.find((s) => s.call === "JMH")!
  // Midnight and noon halfway between Japan and Hawaii.
  const hawaii = { lat: 21, lon: -157 }
  assert.ok(way(7795e3, tokyo.place, hawaii, at("12:00")).score > way(13988.5e3, tokyo.place, hawaii, at("12:00")).score)
  assert.equal(ways(tokyo, hawaii, at("00:00"))[0]!.hz, 13988.5e3)
  // Next door the lowest will do.
  assert.equal(way(4235e3, boston.place, { lat: 42, lon: -71 }, at("03:00")).chance, "good")
  // Without a place of our own nothing is claimed.
  assert.deepEqual(ways(boston, undefined, at("03:00")).map((w) => w.hz), onAir(boston, at("03:00")))
})

test("a high one carries less when the sun has few spots", () => {
  const noon = (year: number) => Date.UTC(year, 0, 1, 15)
  assert.deepEqual([2020, 2027, 2040].map((y) => Math.round(sunspots(noon(y)))), [82, 81, 11])
  const between = sunspots(Date.UTC(2029, 3, 1))
  assert.ok(between > 24 && between < 33)
  const here = { lat: 42, lon: -100 }
  const score = (year: number) => way(17e6, boston.place, here, noon(year)).score
  assert.ok(score(2030) < score(2027))
})

/** Runs the plan second by second. `radio` says where the dial is. */
function run(from: string, seconds: number, picks: string[], more: (ms: number, dial: number) => Partial<Now>, start: Follow = FRESH) {
  let f = start
  let dial = 7e6
  const tuned: [string, number][] = []
  for (let n = 0; n < seconds; n++) {
    const ms = at(from) + n * 1000
    const change = more(ms, dial)
    if (change.dialHz) dial = change.dialHz
    const { next, tune } = follow(f, { ms, picks, here: FN31, dialHz: dial, chart: null, ...change })
    f = next
    if (tune !== null) {
      tuned.push([new Date(ms).toISOString().slice(11, 19), tune])
      dial = tune
    }
  }
  return { f, tuned }
}

test("the radio is tuned in time, and the chart that came is told", () => {
  const start = at("02:33")
  const { f, tuned } = run("02:30", 1200, ["NMF 0233"], (ms) => ({ chart: ms < start + 9000 ? null : { atMs: start + 5000, open: ms < start + 600_000 } }))
  const best = ways(boston, FN31, start)[0]!.hz
  assert.deepEqual(tuned, [["02:32:30", dialOf(best)]])
  assert.match(f.log[0]!.text, /Boston Preliminary surface analysis: received/)
  assert.deepEqual([f.job, f.ended, f.failed[best]], [null, null, 0])
})

test("when nothing comes the next chart is tried on another frequency", () => {
  const { f, tuned } = run("02:30", 1800, ["NMF 0233", "NMF 0254"], () => ({}))
  assert.equal(tuned.length, 2)
  assert.notEqual(tuned[0]![1], tuned[1]![1])
  assert.match(f.log.at(-1)!.text, /not heard on/)
  assert.equal(f.log.at(-1)!.atMs, at("02:33") + LATE_MS + 1000)
})

test("tuning by hand ends the plan, and it does not tune again", () => {
  const { f, tuned } = run("02:30", 1800, ["NMF 0233", "NMF 0254"], (ms) => (ms === at("02:33") ? { dialHz: 14.07e6 } : {}))
  assert.equal(tuned.length, 1)
  assert.match(f.ended!, /radio was tuned/)
})

test("a chart that is coming in, a radio that is gone and one that does not obey", () => {
  assert.deepEqual(run("02:32", 60, ["NMF 0233"], () => ({ chart: { atMs: at("02:20"), open: true } })).tuned, [])
  assert.deepEqual(run("02:32", 60, ["NMF 0233"], () => ({ dialHz: null })).tuned, [])
  const { f, tuned } = run("02:32", 60, ["NMF 0233"], () => ({ dialHz: 7e6 }))
  assert.equal(tuned.length, 1)
  assert.match(f.log[0]!.text, /did not tune there/)
})

test("the sender of a chart follows from its frequency and time, or is not said", () => {
  const dial = (call: string, n = 0) => dialOf(FAX_STATIONS.find((s) => s.call === call)!.khz[n]![0] * 1000)
  assert.equal(sender(dial("JMH"), at("02:42")), "JMH Tokyo, Surface analysis, by the schedule")
  assert.equal(sender(dial("JMH"), at("00:15")), "JMH Tokyo, by the schedule")
  assert.equal(sender(14_074_000, at("02:42")), undefined)
})
