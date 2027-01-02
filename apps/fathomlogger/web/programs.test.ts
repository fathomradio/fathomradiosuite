import assert from "node:assert/strict"
import { test } from "node:test"
import { contestLogNote, holderNote, NEW_PROGRAM, programNote } from "./programs.ts"

test("a program starts off, and the note never claims a contact arrived", () => {
  assert.equal(NEW_PROGRAM.on, false)
  const view = { ...NEW_PROGRAM, sent: 0, problem: "" }
  assert.equal(programNote(view), "Off")
  assert.equal(programNote({ ...view, on: true }), "Waiting for the next contact")
  assert.match(programNote({ ...view, on: true, sent: 2 }), /2 sent.*does not confirm/)
  assert.equal(programNote({ ...view, sent: 2, problem: "nothing listens" }), "nothing listens")
})

test("whether N1MM is heard is told by when", () => {
  const v = { on: true, port: 12060, radio: true, heardMs: 0, station: "", contacts: 0, problem: "" }
  assert.equal(contestLogNote({ ...v, on: false }, 0), "Off")
  assert.equal(contestLogNote(v, 0), "Listening. Nothing heard yet")
  assert.equal(contestLogNote({ ...v, heardMs: 1_000, station: "CONTEST-PC", contacts: 1 }, 5_000), "Heard CONTEST-PC 4 s ago · 1 contact stored or corrected")
  assert.match(contestLogNote({ ...v, heardMs: 1_000 }, 181_000), /3 min ago/)
  assert.equal(contestLogNote({ ...v, problem: "in use" }, 0), "in use")
})

test("a followed radio says whether it is there", () => {
  const v = { on: true, kind: "n3fjp" as const, address: "127.0.0.1:1100", tune: false, fill: false, contacts: true, connected: true, program: "Example Log", freqHz: 14_025_000, stored: 1, problem: "" }
  assert.equal(holderNote(v), "Connected to Example Log · 14.025 MHz · 1 contact stored")
  assert.equal(holderNote({ ...v, freqHz: 0, stored: 0 }), "Connected to Example Log · no radio there")
  assert.equal(holderNote({ ...v, connected: false }), "Connecting…")
  assert.equal(holderNote({ ...v, connected: false, problem: "nothing listens" }), "nothing listens")
  assert.equal(holderNote({ ...v, on: false }), "Off")
})
