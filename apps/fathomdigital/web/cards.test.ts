import assert from "node:assert/strict"
import { test } from "node:test"
import { addLayer, backRect, fill, firstCards, knownFields, MOST_LAYERS, reorder, rgbText, STAGES, wordsOf } from "./cards.ts"

const FIELDS = { mycall: "N0CALL", mygrid: "FN31", call: "", report: "59" }

test("fields are filled, and empty ones are only seen while writing", () => {
  assert.equal(fill("{call} de {mycall}", FIELDS, true), "{call} de N0CALL")
  assert.equal(fill("{call} de {mycall}", FIELDS, false), "de N0CALL")
  assert.equal(fill("UR {report}\n{call}\n\n{nothing}", FIELDS, false), "UR 59\n\n{nothing}")
  assert.equal(fill("{band} {time}", {}, false), "")
  assert.deepEqual(knownFields(Date.parse("2026-12-24T01:02:03Z"), 14_230_000, "martin-1"), { band: "20 m", mhz: "14.230", mode: "Martin 1", date: "2026-12-24", time: "01:02" })
  assert.deepEqual(Object.keys(knownFields(0, null, "pd-120")), ["mode", "date", "time"])
})

test("each stage has a card with the station's callsign", () => {
  const cards = firstCards()
  assert.deepEqual(cards.map((c) => c.stage), Object.keys(STAGES))
  assert.ok(cards.every((c) => wordsOf(c, FIELDS).includes("N0CALL") && !wordsOf(c, FIELDS).includes("{")))
})

test("a background always covers the picture", () => {
  for (const [w, h] of [[320, 256], [800, 616]] as const) for (const zoom of [0.5, 1, 3]) for (const x of [-1, 0, 1]) for (const y of [-1, 1]) for (const [iw, ih] of [[100, 900], [900, 100]] as const) {
    const r = backRect(iw, ih, w, h, { zoom, x, y })
    assert.ok(r.x <= 1e-9 && r.y <= 1e-9 && r.x + r.w >= w - 1e-9 && r.y + r.h >= h - 1e-9)
    assert.ok(Math.abs(r.w / r.h - iw / ih) < 1e-9)
  }
})

test("layers are added, moved and limited", () => {
  let layers = firstCards()[0]!.layers
  assert.deepEqual(reorder(layers, 1, 1).map((l) => l.id), [2, 1, 3])
  assert.equal(reorder(layers, 1, -1), layers)
  for (let n = 0; n < 20; n++) layers = addLayer(layers, { kind: "image", image: null, x: 0.5, y: 0.5, size: 0.3 })
  assert.equal(layers.length, MOST_LAYERS)
  assert.equal(new Set(layers.map((l) => l.id)).size, MOST_LAYERS)
})

test("colours go out without their opacity", () => {
  const rgba = new Uint8ClampedArray(20_000 * 4).map((_, n) => (n % 4 === 3 ? 255 : n % 251))
  const back = Buffer.from(rgbText(rgba), "base64")
  assert.equal(back.length, 60_000)
  assert.deepEqual([back[0], back[3], back[59_999]], [rgba[0], rgba[4], rgba[79_998]])
})
