import assert from "node:assert/strict"
import { test } from "node:test"
import { CallFollower, RUB_OUT_MS } from "./follow-call.ts"
import { fillMessage } from "./messages.ts"

const fill = (call: string) => fillMessage("{CALL} {RST} {EXCH}", { myCall: "N0CALL", call, rst: "599", exch: "001" }, true)
const begun = () => {
  const follower = new CallFollower()
  follower.start("m1", "", "K1AB", "K1AB 5NN TT1", fill)
  return follower
}

test("a call that is finished or corrected goes into the message on the air", () => {
  const f = begun()
  const change = f.typed("", "K1AB", "K1ABC")!
  assert.deepEqual(change, { id: "m1", radio: "", text: "K1ABC 5NN TT1", waitMs: 0 })
  f.asked(change)
  assert.equal(f.heard({ requestId: "m0", phase: "sending", note: "", text: "K1ABC 5NN TT1" }), null)
  assert.deepEqual(f.heard({ requestId: "m1", phase: "sending", note: "", text: "K1ABC 5NN TT1" }), { radio: "", call: "K1ABC", text: "K1ABC 5NN TT1", why: "" })
  // Rubbing out waits for what takes its place.
  assert.equal(f.typed("", "K1ABC", "K1AB")!.waitMs, RUB_OUT_MS)
  assert.equal(f.typed("", "K1AB", "K1ABD")!.waitMs, 0)
})

test("a change that comes too late leaves the message and says why", () => {
  const f = begun()
  f.asked(f.typed("", "K1AB", "K1ABC")!)
  const late = { requestId: "m1", phase: "sending" as const, note: "that part has been sent", text: "K1AB 5NN TT1" }
  assert.deepEqual(f.heard(late), { radio: "", call: "K1AB", text: late.text, why: late.note })
  // The call that went out is the one before, so the operator can send it again.
  assert.equal(f.heard({ ...late, phase: "sent", note: "" }), null)
  assert.equal(f.typed("", "K1ABC", "K1ABD"), null, "it is over")
})

test("only typing over the call of that message changes it", () => {
  // Logged and emptied, then the next call.
  const next = begun()
  assert.equal(next.typed("", "", "W"), null)
  assert.equal(next.typed("", "K1AB", "K1ABC"), null, "it followed no longer")
  // A click put another call there.
  assert.equal(begun().typed("", "W1AMXY", "W1AMX"), null)
  assert.equal(begun().typed("Second", "K1AB", "K1ABC"), null)
  assert.equal(begun().typed("", "K1AB", ""), null)
  const quiet = new CallFollower()
  quiet.start("m2", "", "", "CQ TEST N0CALL", fill)
  assert.equal(quiet.typed("", "", "K"), null)
  // A sender of an older station never says what went out.
  assert.equal(begun().heard({ requestId: "m1", phase: "sending", note: "" }), null)
})
