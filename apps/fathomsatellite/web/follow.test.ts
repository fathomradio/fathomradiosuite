import assert from "node:assert/strict"
import { test } from "node:test"
import { follows, loggedName, listenOffset, modeFor, noUplink, recorded, transmitterAt, uplinkFor, uplinkModeFor, type Follow } from "./follow.ts"
import { readerFor, type Transmitter } from "./transmitters.ts"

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
  const f: Follow = { phase: "following", satellite: 1, target: "TEST-1", dialHz: 435_851_230, downlinkHz: 435_850_000, uplinkDialHz: null, uplinkOffsetHz: 0, noUplink: false, recording: null, antenna: [91.6, 12.2], note: "", until: 1 }
  assert.equal(follows(f), "Tracking TEST-1: dial 435.85123 MHz, antenna 92°, 12° elevation.")
  assert.equal(follows({ ...f, phase: "waiting", dialHz: null, antenna: null }), "Ready to track TEST-1 when it rises.")
  assert.equal(follows({ ...f, phase: "over", note: "The pass ended." }), "TEST-1 is no longer tracked. The pass ended.")
})

test("the uplink says where it sends", () => {
  const f: Follow = { phase: "following", satellite: 1, target: "TEST-1", dialHz: 435_851_230, downlinkHz: 435_850_000, uplinkDialHz: 145_950_300, uplinkOffsetHz: 300.4, noUplink: false, recording: null, antenna: null, note: "", until: 1 }
  assert.equal(follows(f), "Tracking TEST-1: dial 435.85123 MHz, transmits on 145.95030 MHz, 300 Hz above the calculated frequency.")
  assert.equal(follows({ ...f, noUplink: true }), "Tracking TEST-1: dial 435.85123 MHz, no matching uplink.")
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

test("the recording says what is missing from it", () => {
  const r = { file: "TEST-1.wav", seconds: 61.2, mutedS: 0, lostS: 0, holds: "", running: true, error: "" }
  assert.equal(recorded(null), "")
  assert.equal(recorded(r), "Recording: 61 s.")
  assert.equal(recorded({ ...r, file: "" }), "Recording is starting.")
  assert.equal(recorded({ ...r, running: false, mutedS: 12, lostS: 2, error: "The stream ended." }), "Recorded 61 s (12 s silent while you transmitted, 2 s lost) in TEST-1.wav. The stream ended.")
  assert.equal(recorded({ ...r, running: false, holds: "noise" }), "Recorded 61 s in TEST-1.wav. It seems to hold only noise.")
  assert.equal(recorded({ ...r, running: false, holds: "something" }), "Recorded 61 s in TEST-1.wav.")
  assert.equal(recorded({ ...r, file: "", running: false, error: "No sound." }), "No sound.")
})

test("packet and telemetry in BPSK are not the same", () => {
  const read = (mode: string, description: string, baud: number | null = 1200, kind: Transmitter["kind"] = "digital") => readerFor({ ...linear, kind, mode, description, baud })
  assert.equal(read("BPSK", "Mode V/U packet BBS")?.name, "1200 baud BPSK packet")
  assert.equal(read("DBPSK", "Telemetry beacon")?.name, "1200 baud DBPSK telemetry")
  assert.match(read("BPSK", "TX")!.name, /not said which/)
  assert.match(read("BPSK", "Packet and telemetry")!.name, /not said which/)
  assert.equal(read("AFSK", "APRS")?.name, "1200 baud AFSK packet")
  assert.deepEqual(read("FT8", "", null), { name: "FT8 in FathomDigital", mode: "ft8" })
  const mode = (...of: Parameters<typeof read>) => read(...of)?.mode
  assert.equal(mode("BPSK", "packet BBS"), "bpsk-1200")
  assert.equal(mode("BPSK", "TX"), undefined)
  assert.equal(mode("DBPSK", "packet"), undefined)
  assert.equal(mode("AFSK", "APRS"), "packet-1200")
  assert.equal(mode("AFSK", "APRS", 300), undefined)
  assert.equal(mode("GMSK", "AX.25 digipeater", 9600), "packet-9600")
  assert.equal(mode("FSK", "packet", 4800), "fsk-4800")
  assert.equal(mode("GMSK", "telemetry packet", 9600), undefined)
  assert.equal(mode("SSTV", "", null, "sstv"), "sstv")
  assert.equal(read("BPSK31", "", null)?.mode, "psk31")
  assert.equal(read("CW", "", null, "cw")?.name, "CW in FathomCW")
  assert.equal(read("FM", "", null, "fm"), undefined)
  assert.equal(readerFor(undefined), undefined)
})

test("the packets of the HADES satellites are named", () => {
  const hades = { ...linear, satellite: 68446, kind: "digital" as const, mode: "SSDV", description: "SSDV", baud: 800 }
  assert.equal(readerFor(hades)?.mode, "hades")
  assert.equal(readerFor({ ...hades, satellite: 101102, mode: "FSK", description: "Mode U - 800bps FSK TLM" })?.mode, "hades")
  assert.equal(readerFor({ ...hades, satellite: 101101, mode: "BPSK", description: "Mode U - 200bps BPSK TLM", baud: 200 })?.mode, undefined)
  assert.equal(readerFor({ ...hades, satellite: 1 })?.mode, undefined)
})

test("FUNcube telemetry is heard in USB in the middle of the audio", () => {
  const funcube = { ...linear, satellite: 39444, kind: "digital" as const, mode: "BPSK", description: "BPSK Telemetry", baud: 1200 }
  assert.equal(readerFor(funcube)?.mode, "funcube")
  assert.equal(modeFor(funcube), "USB")
  assert.deepEqual(["USB", "PKTUSB", "LSB", "FM"].map(m => listenOffset(funcube, m)), [-1500, -1500, 1500, 0])
  assert.equal(readerFor({ ...funcube, satellite: 1, description: "FUNcube beacon" })?.mode, "funcube")
  assert.equal(readerFor({ ...funcube, satellite: 1 })?.mode, undefined)
  assert.equal(readerFor({ ...funcube, baud: 400 })?.mode, undefined)
  assert.equal(listenOffset({ ...funcube, satellite: 1 }, "USB"), 0)
})
