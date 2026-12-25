import assert from "node:assert/strict"
import { test } from "node:test"
import { fillMemory, modeProblem, NEW_SEND, readSend } from "./src/send.ts"

test("saved send settings read back, and damage is put right", () => {
  const saved = { ...NEW_SEND, output: "Card", keyPort: "/dev/ttyUSB1", keyLine: "rts" as const, charWpm: 28, overallWpm: 24, memories: ["A", "B", "C", "D", "E", "F"] }
  assert.deepEqual(readSend(JSON.stringify(saved)), saved)
  for (const bad of [null, "", "{", "null", "[]"]) assert.deepEqual(readSend(bad), NEW_SEND)
  const fixed = readSend(JSON.stringify({ level: 9, maxKeyS: 1e9, charWpm: 15, overallWpm: 40, memories: ["TU", 7] }))
  assert.deepEqual([fixed.level, fixed.maxKeyS, fixed.overallWpm], [1, 600, 15])
  assert.deepEqual(fixed.memories, ["TU", "", "", "", "", ""])
})

test("a memory is sent whole or not at all", () => {
  assert.deepEqual(fillMemory("{CALL} DE {MYCALL} {MYCALL} <AR>", "K1ABC", "N0CALL"), { text: "K1ABC DE N0CALL N0CALL <AR>" })
  assert.deepEqual(fillMemory(" TU ", "", ""), { text: "TU" })
  for (const [text, call, mine] of [["{CALL}", "", "N0CALL"], ["DE {MYCALL}", "K1ABC", ""], ["", "K1ABC", "N0CALL"], ["{RST}", "K1ABC", "N0CALL"], ["{CALL", "K1ABC", "N0CALL"]]) {
    assert.ok("error" in fillMemory(text, call, mine), text)
  }
})

test("a mode that would not send CW is named", () => {
  for (const fine of [null, "USB", "PKTUSB", "USB-D", "DATA-U"]) assert.equal(modeProblem(fine), null)
  for (const wrong of ["CW", "LSB", "PKTLSB", "FM", "DATA-L"]) assert.match(modeProblem(wrong)!, new RegExp(wrong))
  for (const fine of [null, "CW", "CWR", "CW-U"]) assert.equal(modeProblem(fine, true), null)
  for (const wrong of ["USB", "PKTUSB", "FM"]) assert.match(modeProblem(wrong, true)!, /key works in CW/)
})
