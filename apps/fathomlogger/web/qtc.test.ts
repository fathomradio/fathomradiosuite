import assert from "node:assert/strict"
import { test } from "node:test"

import type { QtcSeries } from "./api.ts"
import { onlyWay, seriesHeard, seriesLine, typedQtcs } from "./qtc.ts"

test("a series is read as it is heard", () => {
  assert.deepEqual(seriesHeard("3/7"), { number: 3, count: 7 })
  assert.deepEqual(seriesHeard(" 12 10 "), { number: 12, count: 10 })
  for (const wrong of ["", "3", "3/11", "0/5", "3/0", "a/5"]) assert.equal(seriesHeard(wrong), null, wrong)
})

test("only lines with something on them are QTCs", () => {
  assert.deepEqual(typedQtcs("1307 DA1AA 431\n\n  09 K1ABC 2 \n"), ["1307 DA1AA 431", "09 K1ABC 2"])
})

test("the way is chosen when only one is allowed", () => {
  assert.equal(onlyWay({ noSending: null, noTaking: "no" }), "send")
  assert.equal(onlyWay({ noSending: "no", noTaking: null }), "take")
  assert.equal(onlyWay({ noSending: null, noTaking: null }), null)
  assert.equal(onlyWay({ noSending: "no", noTaking: "no" }), null)
})

test("a stored series says when, what and with whom", () => {
  const series = { id: 1, contestId: "X", call: "DL1ABC", sent: true, date: "2027-08-14", time: "10:28:00", freqHz: null, band: "15M", mode: "CW", number: 3, lines: [{ time: "1307", call: "K1ABC", number: "4" }] } satisfies QtcSeries
  assert.equal(seriesLine(series), "1028 · sent 3/1 to DL1ABC on 15M")
  assert.equal(seriesLine({ ...series, sent: false, time: "102800", band: null }), "1028 · taken 3/1 from DL1ABC")
})
