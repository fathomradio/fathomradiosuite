// The live score on the Contest Online ScoreBoard: what the page keeps of it.
// The password is in the system's password store and never here.

import type { ContestSetup } from "./api.ts"

const KEY = "fathomlogger.scoreboard"
/** The score goes out this often, when it changed. */
export const BOARD_EVERY_MS = 300_000

export type Board = {
  /** The call of the account there, which can differ from the one on the air. */
  user: string
  /** The contest that posting is on for, or empty. Another contest starts with it off. */
  on: string
  /** The contests whose name there is another one than in the Cabrillo file, by contest. */
  names: Record<string, string>
}

/** One running of a contest. */
export const boardKey = (contest: ContestSetup | null) => (contest ? `${contest.id} ${contest.since ?? ""}` : "")

export const boardOn = (board: Board, contest: ContestSetup | null) => board.on !== "" && board.on === boardKey(contest)

/** Whether the score is another one than the last that was taken. */
export const boardMark = (score: { qsos: number; total: number } | null) => (score && score.qsos > 0 ? `${score.qsos} ${score.total}` : "")

export function readBoard(store: Pick<Storage, "getItem">): Board {
  const text = (v: unknown) => (typeof v === "string" ? v : "")
  try {
    const v = JSON.parse(store.getItem(KEY) ?? "{}") as Partial<Board> | null
    const names = Object.entries(v?.names ?? {}).filter(([, name]) => typeof name === "string")
    return { user: text(v?.user), on: text(v?.on), names: Object.fromEntries(names) }
  } catch {
    return { user: "", on: "", names: {} }
  }
}

export const saveBoard = (store: Pick<Storage, "setItem">, board: Board) => store.setItem(KEY, JSON.stringify(board))
