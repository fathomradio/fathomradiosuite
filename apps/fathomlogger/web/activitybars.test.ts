import assert from "node:assert/strict"
import { test } from "node:test"

import { bandCounts, countText } from "./activitybars.ts"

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
