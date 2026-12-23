import assert from "node:assert/strict"
import { test } from "node:test"

import type { Decode } from "./bus.ts"
import { isDataMode, lineMode, radioTarget, stillTuning, TUNE_MS, type Asked } from "./tuning.ts"

const at = (freqHz: number, mode: string, audioHz?: number) => radioTarget({ freqHz, mode, ...(audioHz !== undefined && { decode: { audioHz } as Decode }) })

test("the radio gets a mode it has, and a decode its own dial", () => {
  assert.deepEqual(at(14_075_200, "FT8", 1200), { freqHz: 14_074_000, mode: "PKTUSB" })
  assert.deepEqual(at(14_074_000, "ft4"), { freqHz: 14_074_000, mode: "PKTUSB" })
  assert.deepEqual(at(14_025_740, "CW"), { freqHz: 14_025_740, mode: "CW" })
  assert.deepEqual([at(7_200_000, "SSB").mode, at(5_357_000, "SSB").mode, at(14_250_000, "SSB").mode], ["LSB", "USB", "USB"])
  assert.deepEqual([at(145_500_000, "FM").mode, at(14_085_000, "RTTY").mode, at(14_100_000, "").mode, at(438_000_000, "DIGITALVOICE").mode], ["FM", "RTTY", null, null])
})

test("nothing is saved with the dial from before the radio moved", () => {
  const asked: Asked = { call: "K1ABD", mode: "FT8", from: 145_000_000, to: 14_074_000, at: 1000 }
  assert.ok(stillTuning(asked, { freqHz: 145_000_000 }, 1500))
  assert.ok(!stillTuning(asked, { freqHz: 14_074_000 }, 1500))
  assert.ok(!stillTuning(asked, { freqHz: 14_090_000 }, 1500), "the operator turned the dial")
  assert.ok(!stillTuning(asked, { freqHz: 145_000_000 }, 1000 + TUNE_MS), "a radio that does not move does not stop the log")
  assert.ok(!stillTuning({ ...asked, from: 14_074_000 }, { freqHz: 14_074_000 }, 1500), "it was there already")
  assert.ok(!stillTuning(null, { freqHz: 1 }, 0) && !stillTuning(asked, null, 1500))
})

test("a data mode stands for the mode of the spot, only where the spot was", () => {
  const asked: Asked = { call: "K1ABD", mode: "FT8", from: 0, to: 14_074_000, at: 0 }
  assert.equal(lineMode({ freqHz: 14_074_000, mode: "PKTUSB" }, asked), "FT8")
  assert.equal(lineMode({ freqHz: 14_080_000, mode: "PKTUSB" }, asked), "PKTUSB")
  assert.equal(lineMode({ freqHz: 14_074_000, mode: "USB" }, asked), "USB")
  assert.ok(["PKTUSB", "USB-D", "DATA-U", "PKTLSB", "DIGU"].every(isDataMode))
  assert.ok(!["USB", "FT8", "CW", "PKT", "RTTY"].some(isDataMode))
})
