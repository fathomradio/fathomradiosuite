import { test } from "node:test"
import assert from "node:assert/strict"
import { countryPart, lookupEntity, parseCty, wpxPrefix } from "./src/cty.ts"
import {
  applyLogEvents,
  buildContest,
  mergeLog,
  readAdif,
  readCabrillo,
  readLog,
  readSavedLog,
  removeContact,
  spotStatus,
  uncut,
} from "./src/contest.ts"
import { exportSettings, readPrefs, DEFAULT_PREFS } from "./src/prefs.ts"

const CTY = `United States:            05:  08:  NA:   37.53:    91.67:     5.0:  K:
    AA,AB,AC,AD,AE,AF,AG,AI,AJ,AK,K,N,W,W6(3)[6],K6(3)[6],
    =KH6/W1AMXY;
Hawaii:                   31:  61:  OC:   21.12:   157.48:    10.0:  KH6:
    AH6,AH7,KH6,KH7,NH6,NH7,WH6,WH7;
Fed. Rep. of Germany:     14:  28:  EU:   51.00:   -10.00:    -1.0:  DL:
    DA,DB,DC,DD,DE,DF,DG,DH,DI,DJ,DK,DL,DM,DN,DO,DP,DQ,DR;
Canada:                   05:  09:  NA:   44.35:    78.75:     5.0:  VE:
    CF,CG,CJ,CK,CY,CZ,VA,VB,VC,VD,VE,VF,VG,VO,VX,VY,
    VE3(4)[4],VA3(4)[4],=VE2AMXM(2);
European Russia:          16:  29:  EU:   53.65:   -41.37:    -4.0:  UA:
    R,U;
Asiatic Russia:           17:  30:  AS:   55.88:   -84.08:    -7.0:  UA9:
    R0,R9,RA0,RA9,U0,U9,UA0,UA9;
Shetland Islands:         14:  27:  EU:   60.50:     1.50:     0.0:  *GM/s:
    =GM3AXET;
`

test("cty.dat lookups follow prefixes, overrides, exact calls and portable rules", () => {
  const cty = parseCty(CTY)
  assert.equal(cty.entities, 7)
  assert.equal(lookupEntity(cty, "K1AMXT")?.prefix, "K")
  assert.equal(lookupEntity(cty, "K1AMXT")?.cq, 5)
  assert.equal(lookupEntity(cty, "W6ABCD")?.cq, 3, "(3) overrides the zone")
  assert.equal(lookupEntity(cty, "KH6ABCD")?.prefix, "KH6", "longest prefix wins over K")
  assert.equal(lookupEntity(cty, "DL1AMXT")?.prefix, "DL")
  assert.equal(lookupEntity(cty, "VE3AMXT")?.cq, 4)
  assert.equal(lookupEntity(cty, "VE2AMXM")?.cq, 2, "exact call")
  assert.equal(lookupEntity(cty, "UA9AMXT")?.prefix, "UA9")
  assert.equal(lookupEntity(cty, "UA3AMXT")?.prefix, "UA")
  assert.equal(lookupEntity(cty, "GM3AXET")?.prefix, "GM/s", "WAE-only star dropped")
  // Portable calls count where they operate from.
  assert.equal(lookupEntity(cty, "DL/K1AMXT")?.prefix, "DL")
  assert.equal(lookupEntity(cty, "K1AMXT/KH6")?.prefix, "KH6")
  assert.equal(lookupEntity(cty, "K1AMXT/4")?.prefix, "K")
  assert.equal(lookupEntity(cty, "K1AMXT/P")?.prefix, "K")
  assert.equal(lookupEntity(cty, "KH6/W1AMXY")?.prefix, "K", "an exact entry beats the prefix")
  assert.equal(lookupEntity(cty, "K1AMXT/MM"), null)
  assert.equal(lookupEntity(cty, "XX9ZZZ"), null)
  assert.equal(countryPart("VE3/K1AMXT"), "VE3")
})

test("WPX prefixes", () => {
  assert.equal(wpxPrefix("K1AMXT"), "K1")
  assert.equal(wpxPrefix("KH6ABCD"), "KH6")
  assert.equal(wpxPrefix("5B4XG"), "5B4")
  assert.equal(wpxPrefix("3DA0AMXT"), "3DA0")
  assert.equal(wpxPrefix("K1AMXT/4"), "K4")
  assert.equal(wpxPrefix("DL/K1AMXT"), "DL0")
  assert.equal(wpxPrefix("VE3/K1AMXT"), "VE3")
  assert.equal(wpxPrefix("K1AMXT/P"), "K1")
})

test("dupes and multipliers", () => {
  const cty = parseCty(CTY)
  const log = [
    { call: "K1AMXT", band: "20" },
    { call: "DL1AMXT", band: "20" },
  ]
  const cqww = buildContest(log, "cqww", cty)
  const prefs = { mults: "cqww" as const, dupes: "band" as const }
  assert.equal(spotStatus({ callsign: "K1AMXT", frequencyKhz: 14025 }, cqww, prefs, cty), "dupe")
  assert.equal(spotStatus({ callsign: "K1AMXT/4", frequencyKhz: 14025 }, cqww, prefs, cty), "dupe", "same station")
  assert.equal(spotStatus({ callsign: "K1AMXT", frequencyKhz: 7025 }, cqww, prefs, cty), "mult", "a new band: country and zone again")
  assert.equal(spotStatus({ callsign: "N7AXZR", frequencyKhz: 14025 }, cqww, prefs, cty), "new", "K zone 5 already worked on 20")
  assert.equal(spotStatus({ callsign: "W6ABCD", frequencyKhz: 14025 }, cqww, prefs, cty), "mult", "zone 3 is new")
  assert.equal(spotStatus({ callsign: "KH6ABCD", frequencyKhz: 14025 }, cqww, prefs, cty), "mult")
  assert.equal(spotStatus({ callsign: "XX9ZZZ", frequencyKhz: 14025 }, cqww, prefs, cty), "unknown")
  assert.equal(spotStatus({ callsign: "N7AXZR", frequencyKhz: 9000 }, cqww, prefs, cty), "unknown")
  assert.equal(
    spotStatus({ callsign: "K1AMXT", frequencyKhz: 7025 }, cqww, { mults: "cqww", dupes: "contest" }, cty),
    "dupe",
    "once per contest",
  )
  // WPX needs no cty.dat.
  const wpx = buildContest(log, "wpx", null)
  const wpxPrefs = { mults: "wpx" as const, dupes: "contest" as const }
  assert.equal(spotStatus({ callsign: "K1ABC", frequencyKhz: 7025 }, wpx, wpxPrefs, null), "new")
  assert.equal(spotStatus({ callsign: "K1ABC/4", frequencyKhz: 7025 }, wpx, wpxPrefs, null), "mult")
  // Country multipliers without cty.dat can't be judged; dupes still can.
  const blind = buildContest(log, "dxcc-band", null)
  assert.equal(spotStatus({ callsign: "N7AXZR", frequencyKhz: 14025 }, blind, { mults: "dxcc-band", dupes: "band" }, null), "unknown")
  assert.equal(spotStatus({ callsign: "K1AMXT", frequencyKhz: 14025 }, blind, { mults: "dxcc-band", dupes: "band" }, null), "dupe")
})

test("logs read from ADIF and Cabrillo", () => {
  const adif = `Fathom ADIF export
<ADIF_VER:5>3.1.4 <EOH>
<CALL:6>K1AMXT <BAND:3>20m <MODE:2>CW <EOR>
<call:7>dl1amxt <freq:7>7.02512 <mode:2>CW <eor>
<CALL:6>N0ABND <MODE:2>CW <EOR>
<CALL:5>K1ABC <BAND:3>40m <MODE:2>CW <SWL:1>Y <EOR>`
  assert.deepEqual(readAdif(adif), [
    { call: "K1AMXT", band: "20" },
    { call: "DL1AMXT", band: "40" },
  ])
  const cabrillo = `START-OF-LOG: 3.0
CONTEST: CQ-WW-CW
QSO: 14025 CW 2026-11-28 0001 N7AMQX          599 05     K1AMXT          599 05     0
QSO:  7012 CW 2026-11-28 0002 N7AMQX          599 05     DL/K1ABC      599 14     0
QSO: 21050 CW 2026-11-28 0003 N7AMQX          599 05     UA9AMXT       599 17
END-OF-LOG:`
  assert.deepEqual(readCabrillo(cabrillo), [
    { call: "K1AMXT", band: "20" },
    { call: "DL/K1ABC", band: "40" },
    { call: "UA9AMXT", band: "15" },
  ])
  assert.equal(readLog(cabrillo).length, 3)
  assert.equal(readLog(adif).length, 2)
})

test("log edits", () => {
  let log = mergeLog([], [{ call: "K1AMXT", band: "20" }, { call: "K1AMXT", band: "20" }])
  assert.equal(log.length, 1)
  log = applyLogEvents(log, [
    { kind: "add", call: "w1amxy", band: "40" },
    { kind: "delete", call: "K1AMXT", band: "20" },
  ])
  assert.deepEqual(log, [{ call: "W1AMXY", band: "40" }])
  assert.deepEqual(removeContact(log, "w1amxy", "40"), [])
  assert.deepEqual(readSavedLog(JSON.stringify([{ call: "k1amxt", band: "20" }, { call: 5 }, null])), [{ call: "K1AMXT", band: "20" }])
  assert.deepEqual(readSavedLog("junk"), [])
})

test("cut numbers", () => {
  assert.equal(uncut("5NN"), "599")
  assert.equal(uncut("ENN"), "599")
  assert.equal(uncut("1TT"), "100")
  assert.equal(uncut("TT1"), "001")
  assert.equal(uncut("A5"), "15")
  assert.equal(uncut("TTT"), "000")
  assert.equal(uncut("123"), "123")
  assert.equal(uncut("NAME"), "NAME")
  assert.equal(uncut("TU"), "TU", "a word, not a number")
  assert.equal(uncut("K1AMXT"), "K1AMXT")
})

test("contest prefs default off and the backup skips cty.dat", () => {
  assert.equal(DEFAULT_PREFS.contestMults, "none")
  assert.equal(DEFAULT_PREFS.contactLogListen, false, "listening for logger contacts is opt-in")
  assert.equal(readPrefs(JSON.stringify({ contestMults: "bogus", contactLogAddress: "" })).contestMults, "none")
  assert.equal(readPrefs(JSON.stringify({ contactLogAddress: "" })).contactLogAddress, "127.0.0.1:12060")
  const data: Record<string, string> = { "fathom.cty": "big", "fathom.log": "[]" }
  const keys = Object.keys(data)
  const backup = exportSettings({ length: keys.length, key: (n) => keys[n] ?? null, getItem: (k) => data[k] ?? null })
  assert.deepEqual(Object.keys(backup.settings), ["fathom.log"])
})

test("a logger's SKIMMER/STATUS colors a call on that band only", async () => {
  const { loggerStatus } = await import("./src/contest.ts")
  const marks = [
    { call: "S52AMXB", khz: 14017, code: "DUPE" },
    { call: "VP8AXDX", khz: 14025, code: "NEWCTY" },
    { call: "K1ABC", khz: 7025, code: "NOTCFM" },
  ]
  assert.equal(loggerStatus({ callsign: "S52AMXB", frequencyKhz: 14019.5 }, marks), "dupe")
  assert.equal(loggerStatus({ callsign: "S52AMXB", frequencyKhz: 7025 }, marks), null)
  assert.equal(loggerStatus({ callsign: "VP8AXDX/P", frequencyKhz: 14025.2 }, marks), "mult")
  assert.equal(loggerStatus({ callsign: "K1ABC", frequencyKhz: 7026 }, marks), "unconfirmed")
  assert.equal(loggerStatus({ callsign: "W1AMXY", frequencyKhz: 7026 }, marks), null)
})

test("only a loopback telnet address counts as this computer only", async () => {
  const { isOpenAddress } = await import("./src/spot-feed.ts")
  assert.equal(isOpenAddress("127.0.0.1:7300"), false)
  assert.equal(isOpenAddress("localhost:7300"), false)
  assert.equal(isOpenAddress("[::1]:7300"), false)
  assert.equal(isOpenAddress("0.0.0.0:7300"), true)
  assert.equal(isOpenAddress("192.168.1.20:7300"), true)
})
