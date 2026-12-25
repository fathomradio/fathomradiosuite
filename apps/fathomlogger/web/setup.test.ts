import assert from "node:assert/strict"
import { test } from "node:test"

import { setupLine, setupSteps, type Now } from "./setup.ts"

const nothing: Now = { profile: null, files: null, bus: { connected: false, owner: null, rig: null, decoders: [], spotsOn: false }, countries: false, contacts: 0 }

test("a new computer has every step left, and each says what it is for", () => {
  const steps = setupSteps(nothing)
  assert.ok(steps.every((s) => !s.done && s.says && s.act))
  assert.equal(setupLine(steps), "0 of 6 are set. The others can wait")
  assert.match(steps[0]!.says, /a call and a grid/)
})

test("a step is done when it works and not when it was only turned on", () => {
  const steps = (more: Partial<Now>) => Object.fromEntries(setupSteps({ ...nothing, ...more }).map((s) => [s.name, s]))
  const bus = { connected: true, owner: "rigctld", rig: null, decoders: [], spotsOn: true }
  assert.equal(steps({ bus }).Radio!.done, false)
  assert.equal(steps({ bus }).Decoders!.done, false)
  assert.equal(steps({ files: { backup: "/usb", backupProblem: "The stick is gone", files: [] } }).Backup!.says, "The stick is gone")
  assert.equal(steps({ files: { backup: "/usb", backupProblem: "The stick is gone", files: [] } }).Backup!.done, false)
})
