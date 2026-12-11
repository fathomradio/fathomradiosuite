import assert from "node:assert/strict"
import test from "node:test"
import { lineChoice } from "./src/serial-lines.ts"

test("blank or missing DTR/RTS is the driver default", () => {
  assert.equal(lineChoice(""), "")
  assert.equal(lineChoice("  "), "")
  assert.equal(lineChoice(undefined), "")
})

test("explicit DTR/RTS choices are kept", () => {
  assert.equal(lineChoice("on"), "ON")
  assert.equal(lineChoice("OFF"), "OFF")
  assert.equal(lineChoice("low"), "OFF")
  assert.equal(lineChoice("Unset"), "Unset")
})
