import assert from "node:assert/strict"
import test from "node:test"

import { alternatives, alternativeText, errorsBetween, keyed, knownCalls, trustText } from "./src/alternatives.ts"

test("two calls are as close as their keying", () => {
  const apart = (a: string, b: string) => errorsBetween(keyed(a), keyed(b))
  assert.equal(apart("K1ABC", "K1ABC"), 0)
  // A pause taken for one between letters, and one lost dit.
  assert.equal(apart("KWMABC", "K1ABC"), 1)
  assert.equal(apart("K8AXL", "K8AXLT"), 2)
  assert.equal(apart("W1AMXY", "W1AMXZ"), 3)
  assert.equal(apart("K1ABC", "N7AMQX"), 3, "no more than one past the most is counted")
})

test("another reading here comes before a call that is only in the list", () => {
  const known = knownCalls("# a list\nK1ABC\nK1AMXT\n\nk1amxr\n!note\nN7AMQX\n")
  assert.equal(known.length, 4)
  const found = alternatives("K1AMXN", "CQ K1AMXN K1AMXR K1AMXR", [], known)
  assert.deepEqual(found.map((a) => a.call), ["K1AMXR", "K1AMXT"])
  assert.equal(alternativeText(found[0]!), "1 element apart, read 2 times here, in Master.scp")
  assert.equal(alternatives("K1AMXN", "K1AMXN", ["K1AMXT"], [])[0]!.confirmed, true)
  assert.deepEqual(alternatives("K1AMXN", "K1AMXN 5NN TU", [], []), [])
})

test("what speaks for a call is said, and nothing about a list that is not loaded", () => {
  assert.equal(trustText("K1ABC", "CQ K1ABC K1ABC", true, knownCalls("K1ABC")), "confirmed, read 2 times, in Master.scp")
  assert.equal(trustText("K1ABC", "K1ABC", false, []), "not confirmed, read 1 time")
  assert.equal(trustText("K1AMXN", "", false, knownCalls("K1ABC")), "not confirmed, read 0 times, not in Master.scp")
})
