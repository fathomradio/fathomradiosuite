import assert from "node:assert/strict"
import { test } from "node:test"
import type { FoundStation } from "./api.ts"
import { callsToAsk, earlier, fromService, looksWhole, standardTime, whoSaid, stationParts } from "./lookup.ts"

const found: FoundStation = {
  call: "K1ABC",
  station: { name: "Avery Example", qth: "Springfield", state: "MA", county: "Hampden", country: "United States", grid: "FN32aa", about: true, iota: "", address: [], class: "E", qslVia: "", lotw: true, eqsl: false, card: null, offset: null, position: "" },
  from: { name: "qrz", qth: "qrz", grid: "callook" },
  home: false,
  askedMs: 1,
  problems: [],
}

test("a station is one line, with where each part came from", () => {
  assert.deepEqual(stationParts(found), ["Avery Example", "Springfield, Hampden, MA · United States · FN32aa, from the address", "class E", "takes LoTW"])
  assert.equal(whoSaid(found), "From QRZ. Grid from Callook.")
  assert.match(stationParts({ ...found, home: true })[1], /^at home: Springfield/)
  assert.ok(fromService(found))
  assert.ok(!fromService({ ...found, from: { name: "log" } }))
})

test("only a whole call is looked up", () => {
  for (const call of ["k1abc", "N0CALL", "VE3/N0CALL", "N0CALL/P"]) assert.ok(looksWhole(call), call)
  for (const call of ["", "K1", "ABC", "123", "K1 ABC"]) assert.ok(!looksWhole(call), call)
})

test("a source moves up one place", () => {
  assert.deepEqual(earlier(["qrz", "hamqth", "callook"], "callook"), ["qrz", "callook", "hamqth"])
  assert.deepEqual(earlier(["qrz", "hamqth", "callook"], "qrz"), ["qrz", "hamqth", "callook"])
})

test("the clock at the station can be on another day", () => {
  const now = new Date("2026-12-20T02:05:00Z")
  assert.equal(standardTime(-300, now), "21:05")
  assert.equal(standardTime(330, now), "07:35")
})

test("a call worked often is asked about once", () => {
  assert.deepEqual(callsToAsk([{ call: "K1ABC" }, { call: "K1ABD" }, { call: "k1abc" }, { call: "SWL" }]), ["K1ABC", "K1ABD"])
})
