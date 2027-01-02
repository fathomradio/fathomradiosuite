import assert from "node:assert/strict"
import test from "node:test"

import type { ContestSetup } from "./api.ts"
import { boardKey, boardMark, boardOn, readBoard, saveBoard } from "./scoreboard.ts"

const contest = (id: string, since: string | null): ContestSetup => ({ id, points: 1, multiplier: "none", since })

test("posting is on for one running of one contest", () => {
  const cw = contest("CQ-WW-CW", "2026-11-28")
  const board = { user: "N0CALL", on: boardKey(cw), names: {} }
  assert.equal(boardOn(board, cw), true)
  assert.equal(boardOn(board, contest("CQ-WW-CW", "2027-11-27")), false)
  assert.equal(boardOn(board, contest("CQ-WPX-CW", "2026-11-28")), false)
  assert.equal(boardOn(board, null), false)
  assert.equal(boardOn({ ...board, on: "" }, null), false)
})

test("nothing goes out before the first contact, or twice", () => {
  assert.equal(boardMark(null), "")
  assert.equal(boardMark({ qsos: 0, total: 0 }), "")
  assert.notEqual(boardMark({ qsos: 1, total: 0 }), boardMark({ qsos: 2, total: 0 }))
})

test("the choice is kept, and a broken one is off", () => {
  let kept: string | null = null
  const store = { getItem: () => kept, setItem: (_: string, v: string) => void (kept = v) }
  assert.deepEqual(readBoard(store), { user: "", on: "", names: {} })
  const board = { user: "N0CALL", on: "X ", names: { WFD: "WFDA-CONTEST" } }
  saveBoard(store, board)
  assert.deepEqual(readBoard(store), board)
  kept = "{broken"
  assert.equal(readBoard(store).on, "")
  kept = JSON.stringify({ on: 5, names: { WFD: 1 } })
  assert.deepEqual(readBoard(store), { user: "", on: "", names: {} })
})
