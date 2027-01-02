import assert from "node:assert/strict"
import test from "node:test"
import { historySearch } from "./history.ts"
import { nextLine } from "./entry.ts"
import { previewBackend } from "./preview.ts"

test("history narrows the whole log before limiting results", async () => {
  let time = new Date("2026-12-17T19:44:59Z")
  const backend = previewBackend(() => time)
  const line = { ...nextLine({ freqHz: 14025000, mode: "CW", myRef: "US-9998" }), call: "K1ABC", comment: "ridge" }
  await backend.log(line, false)
  time = new Date("2026-12-18T00:00:00Z")
  await backend.log({ ...line, call: "W1AMXY" }, false)
  const found = await backend.search("rid US-9998 date:2026-12-17 utc:19:44 call:k1abc band:20m mode:cw", 1)
  assert.deepEqual(found.map(row => row.call), ["K1ABC"])
  assert.equal((await backend.search("date:20261218 utc:0000"))[0].call, "W1AMXY")
  for (const query of ["call:k1*", "call:*abc mode:cw", "park:none date:2026-12", "grid:FN31"]) {
    assert.equal((await backend.search(query)).length, query.startsWith("call") ? 1 : 0, query)
  }
  assert.deepEqual((await backend.search("mypark:us-9998 date:today")).map(row => row.call), ["W1AMXY"])
  assert.equal((await backend.search("date:2026-12")).length, 2)
  for (const query of ["mode:phone", "station:", "mode:SSB", "utc:2500", "call:K1", "band:20m band:20m"]) {
    assert.deepEqual(await backend.search(query), [])
  }
})

test("a station refresh keeps the filter and late replies cannot broaden a selection", async () => {
  const calls: string[] = []
  let shown: string[] = []
  let finish!: (rows: string[]) => void
  const old = new Promise<string[]>(resolve => { finish = resolve })
  const refresh = historySearch<string>(q => {
    calls.push(q)
    return q ? Promise.resolve(["K1ABC"]) : old
  }, rows => { shown = rows }, assert.fail)
  const first = refresh("")
  await refresh(" band:20m ")
  await refresh()
  finish(["K1ABC", "W1AMXY"])
  await first
  assert.deepEqual(calls, ["", "band:20m", "band:20m"])
  assert.deepEqual(shown, ["K1ABC"])
})
