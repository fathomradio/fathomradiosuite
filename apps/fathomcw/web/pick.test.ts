import assert from "node:assert/strict"
import { afterEach, test } from "node:test"
import { sendPick, type Pick } from "./src/pick.ts"

const pick: Pick = { call: "K1ABC", rfHz: 7_030_100, heardMs: 1, copy: "CQ DE K1ABC" }
const world = globalThis as { __TAURI__?: unknown; fetch: unknown }
const realFetch = world.fetch
afterEach(() => {
  delete world.__TAURI__
  world.fetch = realFetch
})

test("the desktop app sends through its shell and shows its reason", async () => {
  const calls: unknown[] = []
  world.__TAURI__ = { core: { invoke: async (command: string, args: object) => calls.push([command, args]) } }
  assert.match(await sendPick(pick, false), /^Sent K1ABC to FathomLogger/)
  assert.deepEqual(calls, [["send_pick", { pick }]])
  world.__TAURI__ = { core: { invoke: () => Promise.reject("FathomLogger is not running.") } }
  assert.equal(await sendPick(pick, false), "FathomLogger is not running.")
})

test("a listener's page posts it, and a page alone sends nothing", async () => {
  const asked: string[] = []
  const answer = (status: number, body: object) => {
    world.fetch = async (url: string, init: { body: string }) => {
      asked.push(`${url} ${init.body}`)
      return new Response(JSON.stringify(body), { status })
    }
  }
  answer(200, { ok: true })
  assert.match(await sendPick(pick, false), /only from the desktop app/)
  assert.deepEqual(asked, [])
  assert.match(await sendPick(pick, true), /^Sent K1ABC/)
  assert.deepEqual(asked, [`/api/pick ${JSON.stringify(pick)}`])
  answer(200, { ok: false, reason: "FathomLogger is not running." })
  assert.equal(await sendPick(pick, true), "FathomLogger is not running.")
  answer(401, {})
  assert.match(await sendPick(pick, true), /API token/)
  answer(404, {})
  assert.match(await sendPick(pick, true), /Update it/)
})
