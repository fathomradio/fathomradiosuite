import assert from "node:assert/strict"
import { test } from "node:test"

import { bandCounts, countText, withAround } from "./activitybars.ts"

const spot = (band: string, call: string, ...sources: string[]) => ({ band, call, sources })

test("each station counts once on a band, and as heard here when one of its spots was", () => {
  const counts = bandCounts([
    spot("10M", "K1ABC", "cluster"), spot("20M", "K1ABC", "cluster"), spot("20M", "K1ABC", "suite", "cluster"), spot("20M", "W1AMXT", "pota"),
    spot("160M", "K1ABD", "suite"), spot("", "K1ABD", "cluster"), spot("23CM", "K1ABD", "cluster"),
  ])
  assert.deepEqual(counts, [
    { band: "160M", here: 1, others: 0 }, { band: "20M", here: 1, others: 1 }, { band: "10M", here: 0, others: 1 }, { band: "23CM", here: 0, others: 1 },
  ])
  assert.deepEqual(counts.slice(0, 2).map(countText), ["160M: 1 station, 1 of them heard here", "20M: 2 stations, 1 of them heard here"])
  assert.deepEqual(bandCounts([]), [])
})

test("what is heard around the station stands beside, also on bands without a spot", () => {
  const counts = bandCounts([spot("20M", "K1ABC", "suite")])
  const heard = [["20M", "FT8", "K1ABC"], ["20M", "FT4", "K1ABC"], ["20M", "CW", "K1ABD"], ["80M", "FT8", "K1ABC"]].map(([band, mode, call]) => ({ band, mode, call }))
  assert.deepEqual(withAround(counts, heard, () => true), [{ band: "80M", here: 0, others: 0, around: 1 }, { band: "20M", here: 1, others: 0, around: 2 }])
  const digital = withAround(counts, heard, (m) => m !== "CW")
  assert.equal(countText(digital[1]), "20M: 1 station, 1 of them heard here, and 1 heard around you")
  assert.deepEqual(withAround([], heard, (m) => m === "SSB"), [])
})
