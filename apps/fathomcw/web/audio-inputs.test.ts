import assert from "node:assert/strict"
import test from "node:test"
import { deviceCameBack, deviceLabel, micConstraints, rememberedDevice } from "./src/audio-inputs.ts"
import { readSettings, writeSettings } from "./src/ui-settings.ts"

test("a saved microphone is kept only while it is still attached", () => {
  const devices = [{ deviceId: "sdr", label: "SDR Audio RX 1" }]
  assert.equal(rememberedDevice("sdr", devices), "sdr")
  assert.equal(rememberedDevice("gone", devices), "")
  assert.equal(rememberedDevice(null, devices), "")
  assert.equal(rememberedDevice("sdr", [{ deviceId: "", label: "" }]), "sdr")
})

test("microphone capture leaves the CW tone alone", () => {
  const chosen = micConstraints("sdr")
  assert.equal(chosen.echoCancellation, false)
  assert.equal(chosen.noiseSuppression, false)
  assert.equal(chosen.autoGainControl, false)
  assert.deepEqual(chosen.deviceId, { exact: "sdr" })
  assert.equal("deviceId" in micConstraints(""), false)
})

test("a lost input reopens only when that device is listed again", () => {
  const builtin = { deviceId: "builtin", label: "Built-in Microphone" }
  const sdr = { deviceId: "sdr", label: "SDR Audio RX 1" }
  assert.equal(deviceCameBack("sdr", [builtin]), false)
  assert.equal(deviceCameBack("sdr", [builtin, sdr]), true)
  assert.equal(deviceCameBack("sdr", [{ deviceId: "", label: "" }]), false)
  assert.equal(deviceCameBack("", []), false)
  assert.equal(deviceCameBack("", [builtin]), true)
})

test("dial, pitch, sideband, dial reference, and copies survive a reload", () => {
  const saved = writeSettings({
    dialKhz: 14025,
    pitchHz: 550,
    sideband: "usb",
    dialReference: "suppressed",
    copies: 3,
    noiseBlanker: "low",
    iqBalance: true,
    transverterKhz: 116000,
    ppm: -1.5,
    pitchFromRadio: false,
  })
  assert.deepEqual(readSettings(saved), {
    dialKhz: 14025,
    pitchHz: 550,
    sideband: "usb",
    dialReference: "suppressed",
    copies: 3,
    noiseBlanker: "low",
    iqBalance: true,
    transverterKhz: 116000,
    ppm: -1.5,
    pitchFromRadio: false,
  })
  assert.equal(readSettings(null).dialKhz, 7000)
  assert.equal(readSettings(null).pitchFromRadio, true)
  assert.equal(readSettings("{").sideband, "cw")
  assert.equal(readSettings(JSON.stringify({ sideband: "am", copies: 0, dialKhz: 10100 })).sideband, "cw")
  assert.equal(readSettings(JSON.stringify({ sideband: "am", copies: 0, dialKhz: 10100 })).copies, 2)
  assert.equal(readSettings(JSON.stringify({ sideband: "am", copies: 0, dialKhz: 10100 })).dialKhz, 10100)
})

test("a device with no label yet still has a name", () => {
  assert.equal(deviceLabel({ deviceId: "abc", label: "" }, 1), "Input 2")
  assert.equal(deviceLabel({ deviceId: "abc", label: "USB Audio CODEC" }, 0), "USB Audio CODEC")
})
