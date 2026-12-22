import assert from "node:assert/strict"
import { test } from "node:test"
import { ago, fallbackIds, feedName, files, standing, status, type Feed, type Kept } from "./remote.ts"
import { bandText, bySatellite, fits, middle, parseRanges, parseWish, ANY, type Transmitter } from "./transmitters.ts"

const feed = (change: Partial<Feed> = {}): Feed => ({
  id: "a", name: "A", from: "https://example.org/", holds: "elements", on: true, credit: "", login: false, own: false, local: false,
  busy: false, wait: 0, good: 1000, count: 97, skipped: 0, error: null, halted: false, version: 1, ...change,
})
const sent = (change: Partial<Transmitter> = {}): Transmitter => ({
  satellite: 1, description: "", kind: "fm", mode: "FM", downlink: [145_800_000, 145_800_000], uplink: null, uplinkMode: null,
  inverting: false, baud: null, amateur: true, unconfirmed: false, updated: "2026-01-02", ...change,
})

test("only files that changed are read again", async () => {
  const asked: string[] = []
  const get = (async (url: string) => {
    asked.push(url)
    return new Response(`text ${asked.length}`)
  }) as unknown as typeof fetch
  const none: ReadonlyMap<string, Kept> = new Map()
  const one = await files({ daily: false, feeds: [feed(), feed({ id: "b", good: null })] }, none, get)
  assert.deepEqual(asked, ["data/file/a"])
  assert.equal(await files({ daily: true, feeds: [feed({ good: 2000 })] }, one, get), one, "the same map, so nothing is worked out again")
  const two = await files({ daily: false, feeds: [feed({ version: 2 })] }, one, get)
  assert.equal(two.get("a")!.text, "text 2")
  assert.equal((await files({ daily: false, feeds: [] }, two, get)).size, 0, "removed")
  const broken = (async () => new Response("", { status: 404 })) as unknown as typeof fetch
  assert.equal(await files({ daily: false, feeds: [feed({ version: 3 })] }, two, broken), two, "the last good text stays")
})

test("a page that the local app does not serve has no downloads", async () => {
  const page = (async () => new Response("<html>", { headers: { "content-type": "text/html" } })) as unknown as typeof fetch
  assert.equal(await status(page), null)
  const app = (async () => Response.json({ daily: true, feeds: [] })) as unknown as typeof fetch
  assert.deepEqual(await status(app), { daily: true, feeds: [] })
})

test("a feed says how it stands", () => {
  assert.equal(standing(feed({ good: null }), 0), "Not downloaded yet")
  assert.equal(standing(feed({ skipped: 2, wait: 7200 }), 1000), "97 satellites, up to date a moment ago, 2 skipped. Can be asked again in 2 h")
  assert.equal(standing(feed({ busy: true, holds: "transmitters" }), 1000 + 7200), "97 transmitters, up to date 2 h ago. Asking now")
  assert.deepEqual([0, 600, 86400, 864000].map(ago), ["a moment", "10 min", "24 h", "10 days"])
  assert.equal(feedName(feed(), [{ name: "A", text: "", imported: 0, on: true, first: false }]), "A (downloaded)")
})

test("satellites are chosen by what they offer", () => {
  const linear = sent({ kind: "linear", downlink: [435_800_000, 435_900_000], uplink: [145_900_000, 146_000_000] })
  assert.ok(fits(linear, ANY) && fits(sent(), ANY))
  assert.ok(fits(linear, { ...ANY, kind: "linear", uplink: true, receive: "430-436" }))
  assert.ok(!fits(sent(), { ...ANY, uplink: true }))
  assert.ok(!fits(linear, { ...ANY, receive: "144 to 148, 50-54" }))
  assert.ok(!fits(sent({ downlink: null }), { ...ANY, receive: "1-2000" }))
  // Text that is not finished yet hides nothing.
  assert.ok(fits(sent(), { ...ANY, receive: "144-" }))
  assert.deepEqual(parseRanges("144-148,"), [[144e6, 148e6]])
  for (const bad of ["x", "148-144", "144-148 420-450"]) assert.equal(parseRanges(bad), null, bad)
  assert.deepEqual(parseWish({ kind: "toString", uplink: 1, receive: 5 }), ANY)
  assert.equal(bandText(linear.downlink!), "435.800 to 435.900 MHz")
  assert.equal(bandText([145_987_500, 145_987_500]), "145.9875 MHz")
  assert.equal(middle(linear.downlink!), 435_850_000)
})

test("the fallback list is used for satellites with an amateur transmitter only", () => {
  const all = [sent({ satellite: 5, amateur: false }), sent({ satellite: 6 }), sent({ satellite: 6, kind: "cw" }), sent({ satellite: 7, amateur: false }), sent({ satellite: 7 })]
  assert.deepEqual(fallbackIds(all), [6, 7])
  assert.deepEqual(bySatellite(all).get(7)!.map(t => t.amateur), [true, false])
})
