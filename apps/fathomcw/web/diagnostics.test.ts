import { test } from "node:test"
import assert from "node:assert/strict"
import { diagnosticsText } from "./src/diagnostics.ts"

const page = {
  live: true,
  input: "USB Audio CODEC (direct)",
  sampleRate: 48000,
  squelchDb: 3,
  sensitivity: 1,
  pitchHz: 700,
  sideband: "cw",
  dialReference: "auto",
  dialKhz: 14053.615,
  maxFps: 30,
  counters: { heard: 18, shown: 0, chars: 0, unconfirmed: 0, levelDbfs: -42.25, lengths: new Map() },
}

test("diagnostics name the counters a quiet band needs", () => {
  const text = diagnosticsText(page, null, new Date("2026-12-11T23:00:00Z"))
  assert.match(text, /channels followed: 18, shown above squelch: 0/)
  assert.match(text, /input level: -42\.3 dBFS/)
  assert.match(text, /squelch: 3 dB/)
  assert.doesNotMatch(text, /Spot port/)
})

test("the shell part adds the radio, spot port and log", () => {
  const text = diagnosticsText(page, {
    version: "0.1.0",
    os: "linux",
    logFile: "/home/op/.local/state/fathom/fathom.log",
    log: ["2026-12-11T23:00:00Z INFO  spots: SKIMMER/QSY 7020.0 kHz: dial 7020000 Hz, mode LSB"],
    cat: { state: "connected", mode: "CW", frequencyHz: 14_053_615, cwPitchHz: 700, link: "rigctld:127.0.0.1:4532" },
    rigctld: { state: "running", pid: 4242, restarts: 2, log: ["rig_open: opened"], version: "Hamlib 4.7.2" },
    spots: { sent: 0, repeats: 0 },
    clients: 1,
  })
  assert.match(text, /CW pitch 700 Hz/)
  assert.match(text, /managed rigctld: running, pid 4242, restarts 2/)
  assert.match(text, /spots sent: 0/)
  assert.match(text, /SKIMMER\/QSY 7020\.0/)
  assert.match(text, /rigctld output\n  rig_open: opened/)
})
