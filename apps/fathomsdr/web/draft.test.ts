import assert from "node:assert/strict"
import { test } from "node:test"
import { adif, canLog, whyNot, type Draft } from "./draft.ts"

const draft: Draft = { call: "N0CALL", hz: 7_106_000, mode: "lsb", utc: "2026-01-01 00:02", report: "57", note: "Müde Station" }

test("the file has what was listened to", () => {
  assert.equal(whyNot(draft), null)
  assert.equal(adif(draft).split("<EOH>\n")[1], "<CALL:6>N0CALL <QSO_DATE:8>20260101 <TIME_ON:4>0002 <FREQ:8>7.106000 <MODE:3>SSB <SUBMODE:3>LSB <RST_SENT:2>57 <COMMENT:12>Mude Station <EOR>\n")
  assert.ok(!adif({ ...draft, mode: "cw", report: "", note: "" }).includes("SUBMODE"))
})

test("a call and a time are needed, and a broadcast is no contact", () => {
  for (const call of ["", "AB", "HELLO", "N0 CALL"]) assert.match(whyNot({ ...draft, call })!, /callsign/)
  for (const utc of ["", "2026-13-01 00:00", "2026-01-01 25:00", "today"]) assert.match(whyNot({ ...draft, utc })!, /UTC/)
  assert.ok(!canLog("wfm"))
  assert.match(whyNot({ ...draft, mode: "wfm" })!, /Broadcast/)
})
