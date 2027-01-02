import assert from "node:assert/strict"
import { test } from "node:test"

import { counted, heardCalls, heardEntities, lastText } from "./heardlist.ts"

const spot = (call: string, entity: string | null, band = "20M", needs: string[] = []) => ({ call, entity, band, needs })

test("entities heard have each station once, the busiest first", () => {
  const spots = [spot("K1ABC", "United States"), spot("K1ABC", "United States", "40M"), spot("K1ABD", "United States"), spot("N0CALL", "Aland Islands", "20M", ["new entity"]), spot("W1AMXY", null)]
  assert.deepEqual(heardEntities(spots), [
    { entity: "United States", calls: ["K1ABC", "K1ABD"], bands: ["20M", "40M"], needed: false },
    { entity: "Aland Islands", calls: ["N0CALL"], bands: ["20M"], needed: true },
  ])
  assert.equal(heardCalls(spots), 4)
})

test("one is not many", () => {
  assert.deepEqual([counted(0, "contact"), counted(1, "contact"), counted(1204, "contact"), counted(2, "entity", "entities")], ["0 contacts", "1 contact", "1,204 contacts", "2 entities"])
})

test("the last contact has its reports, and a way only between two grids", () => {
  const row = { call: "N0CALL", date: "2026-12-25", time: "1944", band: "20M", mode: "CW", rstSent: "599", rstRcvd: "579", grid: "JO01" } as Parameters<typeof lastText>[0]["last"]
  const home = { lat: 41.5, lon: -73 }
  assert.match(lastText({ last: row, lastEntity: "England" }, home, "2026-12-25", "metric"), /^N0CALL 19:44 · 20M CW · 599\/579 · England · .*km · 5\d°$/)
  assert.equal(lastText({ last: { ...row!, grid: null }, lastEntity: null }, home, "2026-12-26", "metric"), "N0CALL 2026-12-25 · 20M CW · 599/579")
  assert.equal(lastText({ last: null, lastEntity: null }, home, "", "metric"), "")
})
