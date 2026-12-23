import assert from "node:assert/strict"
import { test } from "node:test"
import { follows, loggedName, listenOffset, modeFor, noUplink, transmitterAt, uplinkFor, uplinkModeFor, type Follow } from "./follow.ts"
import type { Transmitter } from "./transmitters.ts"

const linear: Transmitter = {
  satellite: 1, description: "", kind: "linear", mode: "USB", downlink: [435_800_000, 435_900_000], uplink: [145_900_000, 146_000_000], uplinkMode: "LSB",
  inverting: true, baud: null, amateur: true, unconfirmed: false, updated: "",
}
const beacon: Transmitter = { ...linear, kind: "cw", downlink: [435_850_000, 435_850_000], uplink: null }

test("a downlink finds its transmitter", () => {
  assert.equal(transmitterAt([linear, beacon], 435_850_000), linear)
  assert.equal(transmitterAt([linear], 435_810_000), linear)
  assert.equal(transmitterAt([linear], 435_700_000), undefined)
  assert.deepEqual([linear, beacon, undefined].map(modeFor), ["USB", "CW", ""])
})

test("the uplink mirrors in an inverting transponder", () => {
  assert.equal(uplinkFor(linear, 435_810_000), 145_990_000)
  assert.equal(uplinkFor({ ...linear, inverting: false }, 435_810_000), 145_910_000)
  assert.equal(uplinkFor(linear, 435_700_000), 146_000_000, "never outside the passband")
  assert.equal(uplinkFor(beacon, 435_850_000), undefined)
})

test("names are logged in their short form", () => {
  assert.deepEqual(["OSCAR 7 (AO-7)", "ISS (ZARYA)", "test-1"].map(loggedName), ["AO-7", "ISS (ZARYA)", "TEST-1"])
})

test("how it stands is a sentence", () => {
  const f: Follow = { phase: "following", satellite: 1, target: "TEST-1", dialHz: 435_851_230, downlinkHz: 435_850_000, uplinkDialHz: null, uplinkOffsetHz: 0, noUplink: false, antenna: [91.6, 12.2], note: "", until: 1 }
  assert.equal(follows(f), "Following TEST-1: dial 435.85123 MHz, antenna 92°, 12° up.")
  assert.equal(follows({ ...f, phase: "waiting", dialHz: null, antenna: null }), "Ready to follow TEST-1 when it rises.")
  assert.equal(follows({ ...f, phase: "over", note: "The pass ended." }), "TEST-1 is no longer followed. The pass ended.")
})

test("the uplink says where it sends", () => {
  const f: Follow = { phase: "following", satellite: 1, target: "TEST-1", dialHz: 435_851_230, downlinkHz: 435_850_000, uplinkDialHz: 145_950_300, uplinkOffsetHz: 300.4, noUplink: false, antenna: null, note: "", until: 1 }
  assert.equal(follows(f), "Following TEST-1: dial 435.85123 MHz, sends on 145.95030 MHz, 300 Hz above the usual.")
  assert.equal(follows({ ...f, noUplink: true }), "Following TEST-1: dial 435.85123 MHz, no uplink for this spot.")
})

test("modes for both ways", () => {
  assert.deepEqual(["USB", "PKTUSB", "CW", "FM"].map(m => uplinkModeFor(linear, m)), ["LSB", "PKTLSB", "CW", "FM"])
  assert.equal(uplinkModeFor({ ...linear, inverting: false }, "USB"), "USB")
  assert.equal(modeFor({ ...linear, kind: "digital", mode: "FT8" }), "USB")
  assert.equal(modeFor({ ...linear, kind: "digital", mode: "BPSK" }), "")
})

test("a beacon is a tone of 600 Hz in a sideband mode", () => {
  assert.deepEqual(["USB", "LSB", "CW", ""].map(m => listenOffset(beacon, m)), [-600, 600, 0, 0])
  assert.equal(listenOffset(linear, "USB"), 0)
})

test("only an uplink that is sure is offered", () => {
  assert.equal(noUplink(linear), "")
  assert.match(noUplink(beacon), /no published/)
  assert.match(noUplink({ ...linear, amateur: false }), /amateur/)
  assert.match(noUplink({ ...linear, unconfirmed: true }), /confirmed/)
  assert.match(noUplink({ ...linear, uplink: [145_900_000, 145_950_000] }), /equally wide/)
  assert.equal(noUplink({ ...linear, uplink: [145_900_000, 145_900_000] }), "")
})
