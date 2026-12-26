import assert from "node:assert/strict"
import test from "node:test"

import { splitOf, splitText, whereToCall } from "./src/split.ts"

const RF = 14_023_000
const dx = (text: string, rfHz = RF) => ({ call: "VP8AXDX", rfHz, text })
const at = (call: string, up: number) => ({ call, rfHz: RF + up })

test("what a station says about where it listens", () => {
  const say = (text: string) => {
    const split = splitOf(dx(text), [])
    return split && [split.said, split.range]
  }
  assert.deepEqual(say("CQ DX DE VP8AXDX VP8AXDX UP"), ["UP", null])
  assert.deepEqual(say("TU UP 2"), ["UP 2", [2000, 2000]])
  assert.deepEqual(say("QRZ VP8AXDX UP2"), ["UP 2", [2000, 2000]])
  assert.deepEqual(say("VP8AXDX UP 1-3"), ["UP 1-3", [1000, 3000]])
  assert.deepEqual(say("VP8AXDX UP 2 UP"), ["UP 2", [2000, 2000]])
  assert.deepEqual(say("VP8AXDX UP UP 5"), ["UP 5", [5000, 5000]])
  assert.deepEqual(say("TU DN 1"), ["DOWN 1", [-1000, -1000]])
  assert.deepEqual(say("VP8AXDX QSX 14028"), ["QSX 14028", [5000, 5000]])
  assert.deepEqual(say("VP8AXDX QSX 028"), ["QSX 028", [5000, 5000]])
  assert.deepEqual(say("TU UP 1 K1AMXT 5NN TU DN 2"), ["DOWN 2", [-2000, -2000]])
})

test("talk and another band are no split", () => {
  for (const text of ["RIG IS WARM UP NOW", "CQ CQ DE VP8AXDX K", "VP8AXDX QSX 7028", "GOT UP 5 AM", "SUN UP"]) {
    assert.equal(splitOf(dx(text), []), null, text)
  }
  assert.equal(splitOf(dx("TU UP VP8AXDX VP8AXDX CQ VP8AXDX CQ VP8AXDX K"), []), null, "it stopped saying so")
})

test("the last one it answered says where it listens now", () => {
  const others = [at("K1AMXT", 1400), at("N7AMQX", 800), at("W9AXYZ", 2600), at("", 1900), at("K6AXSS", -900), at("DL1AMXT", 60_000)]
  const split = splitOf(dx("K1AMXT 5NN TU UP N7AMQX N7AMQX 5NN TU VP8AXDX UP"), others)!
  assert.deepEqual(split.answered, [{ call: "N7AMQX", offsetHz: 800 }, { call: "K1AMXT", offsetHz: 1400 }])
  assert.deepEqual(split.callers, [800, 1400, 1900, 2600])
  assert.equal(whereToCall(split), 800)
  assert.equal(splitText(split), "Works split: it sent UP. It last answered N7AMQX, 0.8 kHz up. 4 stations are heard from 0.8 to 2.6 kHz up.")
  assert.equal(whereToCall(splitOf(dx("TU UP 1-3"), [])!), 2000)
  assert.equal(whereToCall(splitOf(dx("TU UP"), others)!), null)
})

test("two answers away from its frequency show a split nobody announced, and one does not", () => {
  const others = [at("K1AMXT", -1400), at("N7AMQX", -800)]
  assert.equal(splitOf(dx("K1AMXT 5NN TU VP8AXDX"), others), null)
  const split = splitOf(dx("K1AMXT 5NN TU VP8AXDX N7AMQX 599"), others)!
  assert.equal(splitText(split), "Seems to work split. It last answered N7AMQX, 0.8 kHz down. 2 stations are heard from 0.8 to 1.4 kHz down.")
  // On its own frequency they are simply answering.
  assert.equal(splitOf(dx("K1AMXT 5NN TU N7AMQX 5NN TU"), [at("K1AMXT", 20), at("N7AMQX", -60)]), null)
})
