import assert from "node:assert/strict"
import { test } from "node:test"

import { fetchedText, kindOf, stayText } from "./activity.ts"
import { NO_BUS, type BusView } from "./bus.ts"
import { previewBackend } from "./preview.ts"

test("a stay reads as a range and names a second day only when there is one", () => {
  assert.equal(stayText(null, "2026-12-17 1944"), "2026-12-17 1944")
  assert.equal(stayText("2026-12-17 1944", "2026-12-17 1952"), "2026-12-17 1944–1952")
  assert.equal(stayText("2026-12-17 2355", "2026-12-18 0003"), "2026-12-17 2355–2026-12-18 0003")
})

test("the preview keeps heard stations only when asked, and forgetting them leaves the log", async () => {
  const backend = previewBackend()
  let bus: BusView = NO_BUS
  await backend.onBus((view) => (bus = view))
  await backend.setBusSpots(true)
  assert.deepEqual(await backend.activity(""), [])
  await backend.setHistory(true)
  assert.equal(bus.historyOn, true)
  const line = { call: "K1ABC", freqHz: 14_025_000, mode: "CW", rstSent: "599", rstRcvd: "599", exchangeSent: "", exchangeRcvd: "", comment: "", theirRef: "", myRef: "" }
  await backend.log(line, true)
  const kinds = async (query: string) => (await backend.activity(query)).map((r) => kindOf(r)).sort()
  assert.deepEqual(await kinds(""), ["Contact", "Heard", "Heard", "Heard", "Heard", "Heard", "Transfer"])
  assert.deepEqual(await kinds("call:K1ABC"), ["Contact", "Heard"])
  assert.deepEqual(await kinds("call:"), [])
  assert.equal(await backend.forgetHeard("call:K1ABC"), 1)
  assert.deepEqual(await kinds(""), ["Contact", "Heard", "Heard", "Heard", "Heard", "Transfer"])
})

test("reception reports are told as reports, not contacts", () => {
  assert.equal(fetchedText("N0CALL", "by", { reports: 0, oldestMs: 0 }), "PSK Reporter gave no reports from N0CALL.")
  assert.equal(fetchedText("N0CALL", "of", { reports: 1, oldestMs: Date.UTC(2026, 11, 17, 19, 44) }), "Took in 1 report of N0CALL, the oldest from 2026-12-17 1944 UTC. The log is unchanged.")
})
