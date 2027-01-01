import assert from "node:assert/strict"
import test from "node:test"

import type { Judged } from "./rank.ts"
import type { RosterRow } from "./rules.ts"
import { earsText, goOn, onAir, readScan, start, step, stops, USUAL_SCAN, type Scan, type ScanSettings, type Seen, type Step } from "./scan.ts"

const S = 1000
const judged = (rank: number, chance: Judged["chance"] = "good"): Judged => ({ rank, chance, callers: null, busy: false, reasons: [] })
const row = (call: string, freqHz: number, rank: number, over: Partial<RosterRow> = {}): RosterRow => ({
  call, freqHz, mhz: String(freqHz / 1e6), band: "20M", mode: "CW", sources: ["cluster"], reporter: "W1AMXY", comment: "",
  heardMs: 0, dupe: false, needs: ["new park"], watched: [], activations: [], judged: judged(rank), ...over,
})
const A = row("K1ABC", 14_025_000, 50)
const B = row("K1ABD", 14_030_000, 40)
const seen = (at: number, freqHz: number, over: Partial<Seen> = {}): Seen => ({ now: at * S, dial: { freqHz }, rows: [A, B], stops: [A, B], entry: false, stop: "", ...over })
const go = (s: Step): Scan => {
  assert.ok("scan" in s, JSON.stringify(s))
  return s.scan
}
const end = (s: Step) => ("end" in s ? s.end : "goes on")
const settings: ScanSettings = USUAL_SCAN

test("only stations worth a stop are gone to, the best first and each channel once", () => {
  const ft8 = (call: string, audioHz: number, rank: number, snr = -10) => row(call, 14_074_000 + audioHz, rank, {
    mode: "FT8", decode: { id: call, utcMs: 0, program: "WSJT-X", message: "", mode: "FT8", freqHz: 14_074_000 + audioHz, band: "20M", audioHz, snr, dtMs: 0, call, to: "", grid: "", powerDbm: null, doubtful: false, playback: false },
  })
  const rows = [
    B, A, ft8("K1AMXT", 900, 30), ft8("K1AMXR", 2100, 45), ft8("W1AMXT", 500, 60, -24),
    row("N0CALL", 7_030_000, 0), row("W1AMXY", 7_031_000, 70, { judged: judged(70, "poor") }), row("K1AMXY", 7_032_000, 70, { trust: "doubtful" }),
    row("K1AMXP", 7_033_000, 70, { movedTo: "7.04" }), row("K1AMXQ", 7_034_000, 10, { needs: [] }),
  ]
  const calls = (over: Partial<ScanSettings> = {}) => stops(rows, { ...settings, ...over }, (s) => s.call === "K1ABD").map((s) => s.call).join(" ")
  assert.equal(calls(), "K1ABC K1AMXR K1ABD")
  assert.equal(calls({ needed: false }), "K1ABC K1AMXR K1ABD K1AMXQ")
  assert.equal(calls({ heard: true }), "K1ABD")
})

test("it goes round, and the one visited longest ago is next", () => {
  const first = start(seen(1, 7_000_000))
  assert.ok("tune" in first && first.tune?.call === "K1ABC")
  let scan = go(step(go(first), settings, seen(2, 7_000_000)))
  assert.equal(scan.phase, "going")
  scan = go(step(scan, settings, seen(3, 14_025_010)))
  assert.equal(scan.phase, "listening")
  assert.equal(go(step(scan, settings, seen(12, 14_025_010))).phase, "listening")
  const second = step(scan, settings, seen(13, 14_025_010))
  assert.ok("tune" in second && second.tune?.call === "K1ABD")
  scan = go(step(go(second), settings, seen(14, 14_030_000)))
  const third = step(scan, settings, seen(24, 14_030_000))
  assert.ok("tune" in third && third.tune?.call === "K1ABC")
  assert.equal(end(step(scan, settings, seen(24, 14_030_000, { stops: [] }))), "no station is left to go to")
})

const listening = (): Scan => go(step(go(start(seen(1, 7_000_000))), settings, seen(3, 14_025_000)))

test("scans on two radios share the round", () => {
  const C = row("K1AMXT", 7_030_000, 30, { band: "40M" })
  const all = { stops: [A, B, C] }
  const main = go(start(seen(1, 7_000_000, all)))
  const other = go(start(seen(2, 7_000_000, { ...all, others: [main] })))
  assert.deepEqual([main.at.call, other.at.call], ["K1ABC", "K1ABD"])
  assert.equal(go(goOn(main, seen(3, 14_025_000, { ...all, others: [other] }))).at.call, "K1AMXT", "the other one has been to K1ABD")
  assert.equal(end(goOn(main, seen(3, 14_025_000, { stops: [B], others: [other] }))), "the other radio is at the only station left")
  const waits = go(step({ ...main, phase: "listening", arrived: 1 }, settings, seen(30, 14_025_000, { others: [other] })))
  assert.deepEqual([waits.at.call, waits.since], ["K1ABC", 30 * S])
})

test("a station where another receiver hears nothing is left out", () => {
  const signal = (freqHz: number, snr: number | null) => ({ freqHz, mode: "CW", snr })
  const ear = (...signals: ReturnType<typeof signal>[]) => ({ client: "sdr", name: "Loop", signals })
  const calls = (...ears: ReturnType<typeof ear>[]) => stops([A, B], settings, () => true, ears).map((s) => s.call)
  assert.deepEqual(calls(), ["K1ABC", "K1ABD"])
  assert.deepEqual(calls(ear(signal(A.freqHz, null), signal(B.freqHz, 12))), ["K1ABD"])
  // One that was not listened to stays, and so does one that a second receiver hears.
  assert.deepEqual(calls(ear(signal(B.freqHz, null))), ["K1ABC"])
  assert.deepEqual(calls(ear(signal(A.freqHz, null)), ear(signal(A.freqHz, 9))), ["K1ABC", "K1ABD"])
  assert.equal(stops([A], { ...settings, silent: false }, () => true, [ear(signal(A.freqHz, null))]).length, 1)
  assert.equal(onAir(A, []), null)
  assert.equal(earsText([A, B], [ear(signal(A.freqHz, 12), signal(B.freqHz, null))]), "Loop: a signal at 1 of 2 stations")
  assert.equal(earsText([A], []), "")
})

test("a turned dial, a transmission or a silent radio ends it", () => {
  const scan = listening()
  assert.equal(end(step(scan, settings, seen(4, 14_026_000))), "the radio was tuned by hand")
  assert.equal(end(step(scan, settings, seen(4, 14_025_000, { stop: "something transmits" }))), "something transmits")
  assert.equal(end(step(scan, settings, seen(4, 0, { dial: null }))), "the radio is not responding")
  assert.equal(end(step(go(start(seen(1, 7_000_000))), settings, seen(10, 7_000_000))), "the radio did not change frequency")
  assert.equal(end(start(seen(1, 1, { entry: true }))), "finish or clear the entry line first")
  assert.equal(end(goOn(scan, seen(4, 14_025_000, { stop: "something transmits" }))), "something transmits")
})

test("it waits where a station of the list is decoded", () => {
  const heard = (call: string, freqHz: number, at: number, over: Partial<RosterRow> = {}) => row(call, freqHz, 50, { sources: ["suite", "cluster"], ages: { suite: at * S, cluster: 0 }, ...over })
  const after = (rows: RosterRow[]) => go(step(listening(), settings, seen(5, 14_025_000, { rows })))
  assert.equal(after([heard("K1ABC", 14_025_000, 2)]).phase, "listening", "that was before the dial came")
  assert.equal(after([heard("K1ABC", 14_025_000, 4, { trust: "doubtful" })]).phase, "listening")
  assert.equal(after([heard("W1AMXT", 14_025_100, 4)]).phase, "listening", "not one it looks for")
  assert.equal(after([heard("K1ABD", 14_030_000, 4)]).phase, "listening", "another frequency")
  const held = after([heard("K1ABC", 14_025_300, 4)])
  assert.deepEqual([held.phase, held.found], ["holding", "K1ABC"])
  assert.equal(go(step(held, settings, seen(500, 14_025_000))).phase, "holding", "until the operator goes on")
  assert.ok("tune" in goOn(held, seen(500, 14_025_000)))
  assert.equal(go(step(held, { ...settings, holdS: 15 }, seen(19, 14_025_000))).phase, "holding")
  assert.equal(go(step(held, { ...settings, holdS: 15 }, seen(20, 14_025_000))).at.call, "K1ABD")
  // Another program may log it.
  assert.equal(go(step(held, settings, seen(6, 14_025_000, { rows: [{ ...A, dupe: true }, B] }))).at.call, "K1ABD")
})

test("it goes on after the contact is logged or cleared", () => {
  const busy = go(step(listening(), settings, seen(5, 14_025_000, { entry: true })))
  assert.equal(busy.phase, "busy")
  assert.equal(go(step(busy, { ...settings, holdS: 15 }, seen(900, 14_025_000, { entry: true }))).phase, "busy")
  assert.equal(go(step(busy, settings, seen(901, 14_025_000))).at.call, "K1ABD")
})

test("a digital channel is listened to for two periods", () => {
  const ft8 = row("K1AMXT", 14_074_900, 50, { mode: "FT8", periodS: 15 })
  const scan: Scan = { phase: "listening", at: ft8, freqHz: 14_074_900, since: 0, arrived: 0, found: null, visited: new Map() }
  const at = (t: number) => step(scan, { ...settings, dwellS: 5 }, seen(t, 14_074_900))
  assert.ok(!("tune" in at(29)) && "tune" in at(30))
})

test("saved settings that make no sense give the usual ones", () => {
  assert.deepEqual(readScan({ getItem: () => JSON.stringify({ dwellS: 7, holdS: 30, needed: false }) }), { dwellS: 10, holdS: 30, needed: false, heard: false, silent: true })
  assert.deepEqual(readScan({ getItem: () => "{" }), USUAL_SCAN)
})
