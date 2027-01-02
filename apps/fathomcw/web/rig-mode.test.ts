import { test } from "node:test"
import assert from "node:assert/strict"
import { autoTune, effectiveTune, rigModeNote, sidebandFromRig } from "./src/rig-mode.ts"

test("Hamlib mode names pick the sideband the listener and shell use", () => {
  assert.equal(sidebandFromRig("CW"), "cw")
  assert.equal(sidebandFromRig("cwr"), "cw-r")
  assert.equal(sidebandFromRig("PKTUSB"), "usb")
  assert.equal(sidebandFromRig("PKTLSB"), "lsb")
  assert.equal(sidebandFromRig("RTTY"), "lsb")
  assert.equal(sidebandFromRig("RTTYR"), "usb")
  assert.equal(sidebandFromRig("FM"), "usb")
  assert.equal(sidebandFromRig("AM"), "usb")
  for (const voice of ["D-STAR", "C4FM", "P25", "DPMR", "NXDN-VN", "NXDN-N", "DCR"]) assert.equal(sidebandFromRig(voice), "usb", voice)
  assert.equal(sidebandFromRig("IQ"), null)
})

test("Auto keeps CW until a mode is read and treats unknown modes as USB with a note", () => {
  assert.deepEqual(autoTune(null), { sideband: "cw", dial: "carrier" })
  assert.deepEqual(autoTune("CWR"), { sideband: "cw-r", dial: "carrier" })
  assert.deepEqual(autoTune("PKTLSB"), { sideband: "lsb", dial: "suppressed" })
  assert.deepEqual(autoTune("FM"), { sideband: "usb", dial: "suppressed" })
  assert.deepEqual(autoTune("SOMETHING"), { sideband: "usb", dial: "suppressed" })
  assert.match(rigModeNote("SOMETHING") ?? "", /treat it as USB/)
  assert.equal(rigModeNote("CW"), null)
  assert.equal(rigModeNote(""), null)
})

test("Auto dial reference follows the sideband in use, not the radio's mode", () => {
  const lsb = { sideband: "lsb", dial: "suppressed" }
  // Sideband fixed to CW with the radio in LSB: a carrier dial.
  assert.deepEqual(effectiveTune("cw", "auto", lsb), { sideband: "cw", dialReference: "carrier" })
  assert.deepEqual(effectiveTune("usb", "auto", { sideband: "cw", dial: "carrier" }), { sideband: "usb", dialReference: "suppressed" })
  // Both on auto follow the radio.
  assert.deepEqual(effectiveTune("auto", "auto", lsb), { sideband: "lsb", dialReference: "suppressed" })
  // A fixed dial reference is kept.
  assert.deepEqual(effectiveTune("cw", "suppressed", lsb), { sideband: "cw", dialReference: "suppressed" })
})
