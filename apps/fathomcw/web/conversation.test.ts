import assert from "node:assert/strict"
import test from "node:test"

import { conversation, twoSides, type Track } from "./src/conversation.ts"

/** Each part starts at its second, with 200 ms from letter to letter. */
function track(id: string, call: string, rfHz: number, parts: [number, string][]): Track {
  return { id, call, rfHz, chars: parts.flatMap(([at, text], n) => [...(n ? " " : ""), ...text].map((ch, k) => ({ ch, atMs: at * 1000 + k * 200 }))) }
}
const lines = (tracks: Track[], picked: string) => conversation(tracks, picked).map((o) => `${o.from}${o.sure ? "" : "?"}: ${o.text}`)

test("two stations with rows of their own are put in order of time", () => {
  const dx = track("1", "VP8AXDX", 14_023_000, [[0, "CQ DE VP8AXDX UP"], [12, "K1AMXT 5NN"], [22, "TU VP8AXDX UP"]])
  const caller = track("2", "K1AMXT", 14_024_400, [[7, "K1AMXT K1AMXT"], [16, "5NN TU"]])
  const stranger = track("3", "W9AXYZ", 14_024_900, [[6, "W9AXYZ"]])
  const all = [stranger, caller, dx]
  const wanted = ["VP8AXDX: CQ DE VP8AXDX UP", "K1AMXT: K1AMXT K1AMXT", "VP8AXDX: K1AMXT 5NN", "K1AMXT: 5NN TU", "VP8AXDX: TU VP8AXDX UP"]
  assert.deepEqual(lines(all, "1"), wanted)
  assert.deepEqual(lines(all, "2"), wanted, "from either side")
  assert.equal(twoSides(conversation(all, "1")), true)
  assert.equal(twoSides(conversation(all, "3")), false)
  assert.deepEqual(conversation(all, "9"), [])
})

test("one row that holds both sides is split by who signs, then by turns", () => {
  const both = track("1", "K1AMXT", 7_025_000, [
    [0, "CQ DE K1AMXT K1AMXT K"], [8, "K1AMXT DE N7AMQX N7AMQX K"], [17, "N7AMQX DE K1AMXT UR 599 K"], [27, "R R TU UR 579 K"], [35, "N7AMQX TNX 73 DE K1AMXT <SK>"],
  ])
  assert.deepEqual(lines([both], "1"), [
    "K1AMXT: CQ DE K1AMXT K1AMXT K",
    "N7AMQX: K1AMXT DE N7AMQX N7AMQX K",
    "K1AMXT: N7AMQX DE K1AMXT UR 599 K",
    "N7AMQX?: R R TU UR 579 K",
    "K1AMXT: N7AMQX TNX 73 DE K1AMXT <SK>",
  ])
})

test("two copies in one row are put in order, without what one decoder made of the other station", () => {
  const row = track("1", "K1AMXT", 7_030_000, [
    [0, "CQ DE K1AMXT K"], [5, "55HSH6I HE SI5 SHHI4 5"], [14, "N7AMQX DE K1AMXT UR 599 K"],
    [5, "K1AMXT DE N7AMQX N7AMQX K"], [22, "R TU UR 579 K"],
  ])
  assert.deepEqual(lines([row], "1"), [
    "K1AMXT: CQ DE K1AMXT K", "N7AMQX: K1AMXT DE N7AMQX N7AMQX K", "K1AMXT: N7AMQX DE K1AMXT UR 599 K", "N7AMQX?: R TU UR 579 K",
  ])
})

test("one station that pauses keeps its turn, and an empty row says nothing", () => {
  const slow = track("1", "K1AMXT", 7_025_000, [[0, "CQ CQ"], [6, "DE K1AMXT"]])
  assert.deepEqual(lines([slow], "1"), ["K1AMXT: CQ CQ DE K1AMXT"])
  assert.deepEqual(conversation([track("1", "", 7_025_000, [])], "1"), [])
  assert.deepEqual(lines([track("1", "", 7_025_000, [[0, "TU 73"]])], "1"), ["?: TU 73"])
})
