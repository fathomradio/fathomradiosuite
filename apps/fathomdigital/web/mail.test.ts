import assert from "node:assert/strict"
import { test } from "node:test"

import type { Incoming, Outgoing } from "./api.ts"
import { incomingLine, mailPath, newMail, outgoingLine, whyNotText } from "./mail.ts"

const out = (over: Partial<Outgoing>): Outgoing => ({ number: 1, to: "N0CALL-7", from: "N0CALL", text: "hello", transmissions: 1, state: "sent", ...over })
const got = (over: Partial<Incoming>): Incoming => ({ number: 1, from: "N0CALL-7", to: "N0CALL", text: "hello", id: "42", first_heard_ms: 0, last_heard_ms: 0, acknowledged: 0, ...over })

test("only an answer from the other station counts as delivered", () => {
  assert.match(outgoingLine(out({})), /No answer yet/)
  assert.match(outgoingLine(out({ state: "acknowledged" })), /Acknowledged by N0CALL-7/)
  assert.match(outgoingLine(out({ state: "expired" })), /may still have arrived/)
  assert.match(outgoingLine(out({ state: "sending" })), /may have been transmitted/)
})

test("mail that wants an answer is counted until it gets one", () => {
  const inbox = [got({}), got({ acknowledged: 1 }), got({ id: null })]
  assert.equal(newMail({ call: null, outbox: [], inbox, problem: null }), 1)
  assert.deepEqual(inbox.map(incomingLine), ["Not acknowledged", "You acknowledged it", "Does not ask for acknowledgement"])
})

test("text and path are checked before they are saved", () => {
  assert.equal(whyNotText("net at seven"), null)
  assert.match(whyNotText("x".repeat(70))!, /3 characters too long/)
  assert.match(whyNotText("a{b")!, /Plain/)
  assert.match(whyNotText("grüße")!, /Plain/)
  assert.deepEqual(mailPath("wide1-1, wide2-1"), ["WIDE1-1", "WIDE2-1"])
  assert.deepEqual(mailPath(" "), [])
})
