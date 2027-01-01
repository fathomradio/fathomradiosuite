import assert from "node:assert/strict"
import { test } from "node:test"
import { changeReceiver, liveLineSamples, liveState, liveView, moveFor, samplesFrom } from "./live.ts"
import { LINES } from "./recording.ts"

const says = (body: string, type: string, status = 200) => (async () => new Response(body, { status, headers: { "content-type": type } })) as typeof fetch

test("a page without a receiver says so, and one that is opening waits", async () => {
  assert.equal(await liveState(says("<!doctype html>", "text/html")), null)
  assert.equal(await liveState(says("", "text/plain", 404)), null)
  assert.equal((await liveState(says('{"id":3}', "application/json")))!.id, 3)
  await assert.rejects(liveState(says("nothing has arrived yet", "text/plain", 409)), /nothing has arrived/)
})

test("a change that is refused says why", async () => {
  assert.deepEqual(await changeReceiver({ centerHz: 7e6 }, says('{"centerHz":7000000}', "application/json")), { centerHz: 7e6 })
  await assert.rejects(changeReceiver({ gainDb: null }, says("this receiver has no gain", "text/plain", 409)), /no gain/)
})

test("lines stay what they are while the picture moves", () => {
  const span = { low: -500, high: 500 }
  const a = liveView(span, 48000, 1_000_000, 10)
  const b = liveView(span, 48000, 1_010_000, 10)
  const step = (a.to - a.from) / LINES
  assert.equal(step, 1200)
  assert.equal((b.from - a.from) % step, 0)
  assert.ok(a.to <= 1_000_000 && a.to > 1_000_000 - step)
  // At the start there is nothing above yet.
  assert.ok(liveView(span, 48000, 100, 10).from < 0)
})

test("a line never needs samples that have not come", () => {
  assert.deepEqual(liveLineSamples(12000, 1200, 1024), [12000, 13200])
  assert.deepEqual(liveLineSamples(12000, 300, 1024), [12300 - 1024, 12300])
  assert.deepEqual(liveLineSamples(0, 60000, 1024), [60000 - 4096, 60000])
})

test("the receiver moves only for a signal outside what it gives", () => {
  const r = { dialHz: 7_100_000, widthHz: 2700, mode: "usb" as const }
  assert.equal(moveFor(r, 7_090_000, 48000), null)
  assert.equal(moveFor(r, 7_079_000, 48000), 7_112_000)
  assert.equal(moveFor({ ...r, mode: "am", widthHz: 10000 }, 1e6, 12000), 7_100_000)
})

test("threads get the whole address", () => {
  assert.equal(samplesFrom(2, "http://127.0.0.1:43122/#x"), "http://127.0.0.1:43122/samples?id=2")
})
