import assert from "node:assert/strict"
import { test } from "node:test"

import type { ScreenLine } from "./api.ts"
import { listText, readVideo, saveVideo, widthOf } from "./video.ts"

test("the video is off until it is turned on, and damage turns it off", () => {
  const kept = new Map<string, string>()
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) }
  const usual = { on: false, address: "127.0.0.1", port: 7350, lines: 1080, rate: 10 }
  assert.deepEqual(readVideo(store), usual)
  saveVideo({ on: true, address: "192.168.1.20", port: 8100, lines: 720, rate: 25 }, store)
  assert.deepEqual(readVideo(store), { on: true, address: "192.168.1.20", port: 8100, lines: 720, rate: 25 })
  for (const bad of ["{", "7", '{"on":1,"lines":481,"rate":99,"address":"example.com","port":80}']) {
    kept.set("fathomlogger.video", bad)
    assert.deepEqual(readVideo(store), usual)
  }
})

test("the sizes are those of the encoder", () => {
  assert.deepEqual([480, 720, 1080, 1440, 2160].map(widthOf), [854, 1280, 1920, 2560, 3840])
})

test("the list fits beside the map", () => {
  const line: ScreenLine = { call: "K1ABC", mhz: "14.025", mode: "CW", place: "US-0001", why: "", heardMs: 0 }
  const now = new Date("2027-01-01T12:34:56Z")
  for (const lines of [480, 1080, 2160]) {
    const { places, room, size } = listText(Array.from({ length: 60 }, () => line), widthOf(lines), lines, now)
    assert.equal(places[0]!.text, "Spots at 12:34 UTC")
    assert.equal(places[1]!.text, "K1ABC  14.025  CW")
    assert.ok(places.length > 15 && room > lines / 2)
    assert.ok(places.every((p) => p.y < lines - size / 4 && p.x >= lines))
  }
  assert.equal(listText([], 1280, 720, now).places[1]!.text, "No spots now")
})
