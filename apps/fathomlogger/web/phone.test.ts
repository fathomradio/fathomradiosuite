import assert from "node:assert/strict"
import { test } from "node:test"

import { changeMode, nextLine } from "./entry.ts"
import { capturePhone, fromBox, onOtherBand, toBox } from "./phone.ts"

const line = { ...nextLine({ freqHz: 14_025_000, mode: "CW", myRef: "" }), call: "K1ABC" }

test("a phone contact takes the radio's frequency, whatever decoder is open", () => {
  const got = capturePhone(line, { freqHz: 7_200_000, mode: "LSB" }, 5)
  assert.deepEqual([got.freqHz, got.mode, got.submode, got.startMs, got.rstSent, got.call], [7_200_000, "SSB", "LSB", 5, "59", "K1ABC"])
  const cw = capturePhone(line, { freqHz: 14_250_000, mode: "CW" }, 5)
  assert.deepEqual([cw.mode, cw.submode], ["SSB", "USB"])
  assert.equal(capturePhone(line, { freqHz: 5_357_000, mode: "SSB" }, 5).submode, "USB")
  const fm = capturePhone(line, { freqHz: 146_520_000, mode: "FM" }, 5)
  assert.deepEqual([fm.mode, fm.submode], ["FM", undefined])
  assert.equal(capturePhone(line, null, 5).freqHz, 14_025_000)
})

test("another mode drops the submode, and the next contact starts clean", () => {
  const got = capturePhone(line, { freqHz: 7_200_000, mode: "LSB" }, 5)
  assert.equal(changeMode(got, "AM").submode, undefined)
  assert.equal(changeMode(got, "SSB").submode, "LSB")
  const next = nextLine(got)
  assert.deepEqual([next.startMs, next.endMs, next.submode, next.band], [undefined, undefined, undefined, undefined])
})

test("another band drops a frequency that is not on it", () => {
  assert.equal(onOtherBand(line, "20M"), line)
  const moved = onOtherBand(line, "40M")
  assert.deepEqual([moved.freqHz, moved.band], [null, "40M"])
})

test("a time box reads back as it was shown, in UTC and local time", () => {
  const ms = Date.UTC(2026, 11, 23, 3, 4, 5)
  assert.equal(toBox(ms, false), "2026-12-23T03:04:05")
  for (const local of [true, false]) assert.equal(fromBox(toBox(ms, local), local), ms)
  assert.equal(fromBox("2026-12-23T03:04", false), Date.UTC(2026, 11, 23, 3, 4))
  assert.equal(toBox(Date.UTC(2026, 11, 23, 3, 4), false), "2026-12-23T03:04", "as a browser writes it")
  assert.equal(fromBox("", false), null)
})
