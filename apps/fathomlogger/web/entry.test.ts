import assert from "node:assert/strict"
import test from "node:test"

import { previewBackend } from "./preview.ts"
import { changeMode, defaultReport, spotDraft, evenMhz, formatFrequency, nextLine, normalize, parseFrequency, utcClock } from "./entry.ts"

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
  assert.equal(parseFrequency("1296.1"), 1_296_100_000)
  assert.equal(parseFrequency("1840"), 1_840_000)
  assert.equal(parseFrequency("10368.1"), 10_368_100_000)
  assert.equal(parseFrequency("10110"), 10_110_000)
  assert.equal(parseFrequency("10.11g"), 10_110_000_000)
  for (const hz of [3_456_100_000, 10_110_000_000, 10_368_100_000, 24_192_000_000, 134_928_100_000]) assert.equal(parseFrequency(formatFrequency(hz)), hz)
  assert.equal(formatFrequency(10_368_100_000), "10368.1")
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

test("drafting a spot preserves the activation and waits for review", async () => {
  const backend = previewBackend(() => new Date("2026-12-20T19:51:00Z"))
  await backend.setBusSpots(true)
  const spot = (await backend.busView()).spots[0]
  const line = nextLine({ freqHz: 7200000, mode: "SSB", myRef: "US-9998" })
  const draft = spotDraft(line, spot)!
  assert.equal(draft.myRef, line.myRef)
  assert.equal(draft.comment, "")
  assert.equal(draft.rstSent, "599")
  assert.equal(draft.call, spot.call)
  assert.equal(draft.freqHz, spot.freqHz)
  assert.equal((await backend.search("", 20)).length, 0)
  assert.equal((await backend.log(draft, false)).kind, "saved")
  assert.equal((await backend.search("", 20)).length, 1)
})

test("a spot cannot overwrite unfinished work or inherit a previous mode", () => {
  const line = nextLine({ freqHz: 7024000, mode: "CW", myRef: "" })
  const spot = { freqHz: 14200000, mode: "", call: "K1ABC" }
  for (const field of ["call", "comment", "rstSent", "rstRcvd", "exchangeSent", "exchangeRcvd", "theirRef"]) {
    assert.equal(spotDraft({ ...line, [field]: "edited" }, spot), null)
  }
  assert.equal(spotDraft(line, spot)?.mode, "")
  assert.equal(spotDraft(line, { ...spot, mode: "SSB" })?.rstRcvd, "59")
})

test("a mode filled in after drafting updates only the suggested reports", () => {
  const line = nextLine({ freqHz: 14200000, mode: "", myRef: "" })
  const phone = changeMode({ ...line, rstRcvd: "55" }, "SSB")
  assert.equal(phone.rstSent, "59")
  assert.equal(phone.rstRcvd, "55")
})

test("a satellite carries over, and a spot leaves it", () => {
  const line = nextLine({ freqHz: 145_950_000, mode: "SSB", myRef: "", satellite: "AO-7", downHz: 29_450_000 })
  assert.deepEqual([nextLine(line).satellite, nextLine(line).downHz], ["AO-7", 29_450_000])
  assert.equal("satellite" in spotDraft(line, { call: "K1ABC", freqHz: 14_025_000, mode: "CW" })!, false)
  assert.equal("satellite" in nextLine({ freqHz: 1, mode: "", myRef: "" }), false)
})

test("a list of frequencies has at least three decimals", () => {
  assert.equal(evenMhz("145"), "145.000")
  assert.equal(evenMhz("14.25"), "14.250")
  assert.equal(evenMhz("14.0745"), "14.0745")
  assert.equal(evenMhz("10.368100005G"), "10.368100005G")
  assert.equal(evenMhz(""), "")
})
