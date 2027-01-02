import assert from "node:assert/strict"
import { test } from "node:test"

import type { WinlinkEntry, WinlinkView } from "./api.ts"
import { parseSettings } from "./settings.ts"
import { alsoOf, answerTo, degrees, forStation, listOf, stateText, unreadOf, wayOf, whyNotConnect, whyNotWait } from "./winlink.ts"

const message = (over: Partial<WinlinkEntry>): WinlinkEntry => ({ number: 1, date_ms: 0, from: "SMTP:someone@example.org", to: ["N0CALL"], cc: [], subject: "Hello", packed: null, files: [], state: "received", unread: true, ...over })
const view = (over: Partial<WinlinkView>): WinlinkView => ({ internet: false, messages: [], doing: null, ended: null, problem: null, ...over })

test("nothing connects over the internet until it is turned on", () => {
  const settings = { ...parseSettings(null), winlinkCall: "N0CALL" }
  assert.deepEqual(wayOf(settings), { way: "internet" })
  assert.match(whyNotConnect(settings, view({}))!, /Turn on/)
  assert.equal(whyNotConnect(settings, view({ internet: true })), null)
  assert.match(whyNotConnect(parseSettings(null), view({ internet: true }))!, /callsign/)
})

test("a way by radio names its gateway and stays on this computer", () => {
  const settings = parseSettings(JSON.stringify({ winlinkCall: "N0CALL", winlinkWay: "packet", winlinkTo: " k1abc-10 ", winlinkTnc: "192.0.2.1:8000", winlinkPort: 99, winlinkVia: "k1abd, n0call-1" }))
  assert.deepEqual(wayOf(settings), { way: "packet", tnc: "127.0.0.1:8000", port: 0, to: "K1ABC-10", via: ["K1ABD", "N0CALL-1"] })
  assert.equal(whyNotConnect(settings, view({})), null)
  assert.match(whyNotConnect({ ...settings, winlinkTo: "" }, view({}))!, /gateway/)
  assert.deepEqual(wayOf({ ...settings, winlinkWay: "modem", modem: "localhost:8303" }), { way: "modem", addr: "127.0.0.1:8303", to: "K1ABC-10" })
})

test("other calls are fetched for once, and without one's own", () => {
  const settings = parseSettings(JSON.stringify({ winlinkCall: "n0call", winlinkAlso: "ocann, K1ABC ocann;N0CALL" }))
  assert.deepEqual(alsoOf(settings), ["OCANN", "K1ABC"])
  assert.deepEqual(alsoOf(parseSettings(null)), [])
})

test("a call is waited for only where no other part would answer", () => {
  const settings = { ...parseSettings(null), winlinkCall: "N0CALL", winlinkWay: "modem" as const }
  assert.equal(whyNotWait(settings), null)
  assert.match(whyNotWait({ ...settings, files: true })!, /Files/)
  assert.equal(whyNotWait({ ...settings, files: true, winlinkWay: "packet" }), null)
  assert.match(whyNotWait({ ...settings, winlinkCall: " " })!, /callsign/)
})

test("a station that is no gateway gets what is for itself alone", () => {
  const waiting = { state: "waiting" as const, unread: undefined }
  const messages = [message({ ...waiting, to: ["K1ABC-7"] }), message({ ...waiting, to: ["K1ABC", "K1ABD"] }), message({ ...waiting, to: ["K1ABC"], cc: ["SMTP:a@example.org"] }), message({ to: ["K1ABC"] })]
  assert.equal(forStation(view({ messages }), "k1abc"), 1)
  assert.equal(stateText(message({ state: "delivered", station: "K1ABC" })), "Delivered to K1ABC")
})

test("a message at the gateway does not count as read", () => {
  assert.match(stateText(message({ state: "delivered" })), /unknown/)
  assert.match(stateText(message({ state: "waiting", packed: 2048 })), /2\.0 KB/)
  assert.equal(unreadOf(view({ messages: [message({}), message({ unread: false }), message({ state: "waiting", unread: undefined })] })), 1)
})

test("an answer goes to the sender and quotes the text", () => {
  const answer = answerTo(message({}), "One\nTwo\n")
  assert.deepEqual([answer.to, answer.subject], ["someone@example.org", "Re: Hello"])
  assert.match(answer.body, /> One\n> Two\n$/)
  assert.equal(answerTo(message({ subject: "RE: Hello" }), "").subject, "RE: Hello")
})

test("addresses and degrees are read as people type them", () => {
  assert.deepEqual(listOf("K1ABC; someone@example.org,N0CALL "), ["K1ABC", "someone@example.org", "N0CALL"])
  assert.equal(degrees("-41,5", 90), -41.5)
  for (const wrong of ["", "91", "41 30", "1e1"]) assert.equal(degrees(wrong, 90), null)
})
