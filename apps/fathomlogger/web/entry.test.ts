import assert from "node:assert/strict"
import test from "node:test"

import { defaultReport, formatFrequency, nextLine, normalize, parseFrequency, utcClock } from "./entry.ts"

test("reports start at 599 for CW and digital and 59 for phone", () => {
  assert.equal(defaultReport("CW"), "599")
  assert.equal(defaultReport("ft8"), "599")
  assert.equal(defaultReport("SSB"), "59")
  assert.equal(defaultReport(" fm "), "59")
})

test("frequencies read as MHz or kHz and print as MHz", () => {
  assert.equal(parseFrequency("14.025"), 14_025_000)
  assert.equal(parseFrequency("14025"), 14_025_000)
  assert.equal(parseFrequency("7,0305"), 7_030_500)
  assert.equal(parseFrequency(""), null)
  assert.equal(parseFrequency("abc"), null)
  assert.equal(parseFrequency("-3"), null)
  assert.equal(formatFrequency(14_025_000), "14.025")
  assert.equal(formatFrequency(7_030_500), "7.0305")
  assert.equal(formatFrequency(null), "")
})

test("the next line keeps frequency, mode and my reference only", () => {
  const line = nextLine({ freqHz: 7_200_000, mode: "SSB", myRef: "K-0001" })
  assert.deepEqual(line, {
    call: "",
    rstSent: "59",
    rstRcvd: "59",
    exchangeSent: "",
    exchangeRcvd: "",
    comment: "",
    theirRef: "",
    myRef: "K-0001",
    freqHz: 7_200_000,
    mode: "SSB",
  })
})

test("calls and references are upper case, comments as typed", () => {
  assert.equal(normalize("call", "n0call"), "N0CALL")
  assert.equal(normalize("theirRef", "k-0002"), "K-0002")
  assert.equal(normalize("comment", "nice sig"), "nice sig")
})

test("the clock is UTC", () => {
  assert.equal(utcClock(new Date(Date.UTC(2026, 11, 17, 19, 44, 5))), "19:44:05")
})
