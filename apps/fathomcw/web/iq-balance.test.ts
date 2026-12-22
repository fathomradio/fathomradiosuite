import { test } from "node:test"
import assert from "node:assert/strict"
import { diagnosticsText } from "./src/diagnostics.ts"
import { iqBalanceLine, listenerDiagnostics } from "./src/listener-health.ts"
import { DEFAULT_SETTINGS, readSettings, writeSettings } from "./src/ui-settings.ts"

const page = {
  live: true,
  input: "SDR",
  sampleRate: 192000,
  squelchDb: 3,
  sensitivity: 1,
  pitchHz: 700,
  sideband: "cw",
  dialReference: "auto",
  dialKhz: 7030,
  maxFps: 30,
}
const counters = { heard: 1, shown: 1, chars: 0, unconfirmed: 0, levelDbfs: -20, lengths: new Map() }

test("I/Q balance is off until turned on, and is remembered", () => {
  assert.equal(DEFAULT_SETTINGS.iqBalance, false)
  assert.equal(readSettings(null).iqBalance, false)
  assert.equal(readSettings(JSON.stringify({ iqBalance: "yes" })).iqBalance, false)
  assert.equal(readSettings(writeSettings({ ...DEFAULT_SETTINGS, iqBalance: true })).iqBalance, true)
})

test("the line says what is measured apart from what is corrected", () => {
  assert.equal(iqBalanceLine(false, { rejectionDb: 24.13, correcting: false }), "I/Q balance: off. Image rejection 24.1 dB before correction")
  assert.equal(iqBalanceLine(true, { rejectionDb: 24.13, correcting: true }), "I/Q balance: on, correcting. Image rejection 24.1 dB before correction")
  assert.equal(iqBalanceLine(true, null), "I/Q balance: on, not correcting. Image rejection not measured yet")
})

test("diagnostics show the balance for I/Q input only", () => {
  assert.doesNotMatch(diagnosticsText({ ...page, counters }, null), /I\/Q balance/)
  const iq = { ...counters, iq: { rejectionDb: 30, correcting: true } }
  assert.match(diagnosticsText({ ...page, iqBalance: true, counters: iq }, null), /I\/Q balance: on, correcting\. Image rejection 30\.0 dB/)
})

test("a listener page shows the listener's own measurement", () => {
  assert.doesNotMatch(listenerDiagnostics({ iqBalance: null }).join("\n"), /I\/Q balance/)
  assert.match(listenerDiagnostics({ iqBalance: { on: true, rejectionDb: 27.5, correcting: true } }).join("\n"), /on, correcting\. Image rejection 27\.5 dB/)
})
