import assert from "node:assert/strict"
import { test } from "node:test"
import { NEW_PROGRAM, programNote } from "./programs.ts"

test("a program starts off, and the note never claims a contact arrived", () => {
  assert.equal(NEW_PROGRAM.on, false)
  const view = { ...NEW_PROGRAM, sent: 0, problem: "" }
  assert.equal(programNote(view), "Off")
  assert.equal(programNote({ ...view, on: true }), "Waiting for the next contact")
  assert.match(programNote({ ...view, on: true, sent: 2 }), /2 sent.*does not confirm/)
  assert.equal(programNote({ ...view, sent: 2, problem: "nothing listens" }), "nothing listens")
})
