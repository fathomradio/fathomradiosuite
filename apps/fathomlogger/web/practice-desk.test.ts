import assert from "node:assert/strict"
import test, { mock } from "node:test"

import type { Backend, ContestSetup, Profile } from "./api.ts"
import type { BusView } from "./bus.ts"
import { CONTEST_KEY } from "./contest.ts"
import { memoryStore, practiceBackend, seedOf } from "./practice-desk.ts"

const profile = { call: "N0CALL" } as Profile

test("a practice takes over how things look, and nothing that connects", () => {
  const kept: Record<string, string> = { "fathomlogger.messages": "m", "fathomlogger.field.share": "s", "fathomlogger.field.key": "k", "fathomlogger.spots.bus": "on", [CONTEST_KEY]: "old" }
  const contest = { id: "CQ-WW-CW", points: 1, multiplier: "none", since: "2026-11-28", until: "2026-11-30", transmitter: 1 } as ContestSetup
  const seed = seedOf(profile, contest, { getItem: (key) => kept[key] ?? null })
  assert.deepEqual(Object.keys(seed.kept).sort(), [CONTEST_KEY, "fathomlogger.messages"])
  const setup = JSON.parse(seed.kept[CONTEST_KEY]!)
  assert.deepEqual([setup.id, setup.since, setup.until, setup.transmitter], ["CQ-WW-CW", null, null, null])
  assert.equal(JSON.parse(seedOf(profile, null, { getItem: () => null }).kept[CONTEST_KEY]!).sentExchange, "#")
})

test("its store is a store", () => {
  const store = memoryStore({ a: "1" })
  store.setItem("b", "2")
  assert.deepEqual([store.length, store.key(1), store.getItem("a"), store.getItem("c")], [2, "b", "1", null])
  store.removeItem("a")
  assert.equal(store.getItem("a"), null)
})

test("messages go to the made-up stations and never to the real backend", async () => {
  mock.timers.enable({ apis: ["setInterval"] })
  try {
    const asked: string[] = []
    const real = new Proxy({} as Backend, {
      ownKeys: () => ["log", "sendMessage", "changeMessage", "stopMessages", "qsy", "setMarkers", "tellContest", "stationPicked", "armVox", "liveStart", "connectCluster"],
      getOwnPropertyDescriptor: () => ({ configurable: true, enumerable: true }),
      get: (_, name) => async () => {
        asked.push(String(name))
        return { kind: "saved" }
      },
    })
    let now = 0
    const seed = seedOf(profile, null, { getItem: () => null })
    const practice = practiceBackend(real, seed, () => now, { wake() {}, level() {}, play() {}, hush() {}, tune() {}, heard: () => false, speaking: () => false })
    const seen: string[] = []
    await practice.onBus((bus: BusView) => bus.message && seen.push(bus.message.phase))
    assert.equal((await practice.busView()).messages, true)
    assert.equal((await practice.sendMessage("cw", "CQ N0CALL", "F1", 30)).kind, "sent")
    now = 60_000
    mock.timers.tick(30)
    assert.deepEqual(seen, ["sending", "sent"])
    assert.equal((await practice.sendMessage("voice", "cq", "F1", null)).kind, "refused")
    const { requestId } = (await practice.sendMessage("cw", "TU", "F3", 30)) as { requestId: string }
    assert.equal(await practice.stopMessages("another"), false)
    assert.equal(await practice.stopMessages(requestId), true)
    assert.equal(seen.at(-1), "stopped")
    await practice.setMarkers([])
    await practice.tellContest("X", "", false)
    await practice.stationPicked("K1ABC", "", null)
    await assert.rejects(() => practice.armVox(true, false, ""))
    await assert.rejects((practice.connectCluster as () => Promise<unknown>)())
    practice.practice!.change({ mode: "SSB" })
    assert.deepEqual((await practice.busView()).rig, { freqHz: 14_200_000, mode: "SSB", stale: false })
    await practice.sendMessage("cw", "CQ N0CALL", "F1", null)
    now += 1e6
    assert.deepEqual(practice.practice!.screen(), [{ mine: true, text: "CQ N0CALL" }], "written where there is no voice")
    assert.deepEqual(practice.practice!.modes(), ["CW", "SSB", "RTTY"])
    assert.deepEqual(asked, [])
    await practice.log({ call: "K1ABC", exchangeRcvd: "1" } as never, false, null)
    assert.deepEqual(asked, ["log"], "the practice's own log")
  } finally {
    mock.timers.reset()
  }
})
