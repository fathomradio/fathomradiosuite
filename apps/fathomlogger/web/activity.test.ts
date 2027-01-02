import assert from "node:assert/strict"
import { test } from "node:test"

import { fetchedText, kindOf, stayText, withClips } from "./activity.ts"
import { NO_BUS, type BusView } from "./bus.ts"
import type { Clip } from "./voice.ts"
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
  assert.deepEqual(await kinds(""), ["Contact", "Equipment", "Frequency", "Heard", "Heard", "Heard", "Heard", "Heard", "Heard", "Message", "Transfer"])
  assert.deepEqual(await kinds("call:K1ABC"), ["Contact", "Heard"])
  assert.deepEqual(await kinds("call:"), [])
  assert.equal(await backend.forgetHeard("call:K1ABC"), 1)
  assert.deepEqual(await kinds(""), ["Contact", "Equipment", "Frequency", "Heard", "Heard", "Heard", "Heard", "Heard", "Message", "Transfer"])
  // One kind by itself.
  assert.deepEqual((await backend.activity("", "frequency")).map(kindOf), ["Frequency"])
  assert.equal(await backend.forgetHeard("", "heard"), 5)
  assert.deepEqual(await kinds(""), ["Contact", "Equipment", "Frequency", "Message", "Transfer"])
})

test("reception reports are told as reports, not contacts", () => {
  assert.equal(fetchedText("N0CALL", "by", { reports: 0, oldestMs: 0 }), "PSK Reporter gave no reports from N0CALL.")
  assert.equal(fetchedText("N0CALL", "of", { reports: 1, oldestMs: Date.UTC(2026, 11, 17, 19, 44) }), "Took in 1 report of N0CALL, the oldest from 2026-12-17 1944 UTC. The log is unchanged.")
})

test("a recording is marked on its contact, and one without a contact is its own row", () => {
  const row = (contact: number | null, at: string) => ({ contact, happened: null, at, since: null, call: "K1ABC", mhz: "14.25", band: "20m", mode: "SSB", heardBy: "", comment: "" })
  const clip = (id: string, contact: number | null, call: string, hour: number): Clip => ({ id, contact, call, atMs: Date.UTC(2026, 11, 23, hour, 5), seconds: 20, freqHz: null, mode: "SSB", keep: false, text: "" })
  const rows = [row(7, "2026-12-23 1412"), row(null, "2026-12-23 1000"), row(8, "2026-12-23 0900")]
  const clips = [clip("a", 7, "K1ABC", 14), clip("b", null, "K1ABD", 12)]
  const all = withClips(rows, clips, "")
  assert.deepEqual(all.map((r) => [r.at.slice(11), kindOf(r), r.clips.map((c) => c.id).join()]), [["1412", "Contact", "a"], ["1205", "Recording", "b"], ["1000", "Heard", ""], ["0900", "Contact", ""]])
  assert.equal(withClips(rows, clips, "call:k1abd date:2026-12-23").length, 4)
  assert.equal(withClips(rows, clips, "call:K1ABC").length, 3)
  assert.equal(withClips(rows, clips, "band:20m").length, 3, "a recording has no band to search")
})
