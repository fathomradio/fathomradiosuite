import { Button } from "@fathom/ui"
import { useCallback, useEffect, useRef, useState } from "react"

import type { Backend, CabrilloHeader, ContestSetup, ContestView } from "./api.ts"
import { BOARD_EVERY_MS, boardKey, boardMark, boardOn, readBoard, saveBoard, type Board } from "./scoreboard.ts"

export type BoardState = {
  board: Board
  on: boolean
  /** How the last posting went. */
  said: string
  busy: boolean
  change: (board: Partial<Board>) => void
  post: () => void
}

/** Posts the score while that is on. It lives in the window and not in the dialog, which may be closed. */
export function useScoreboard(backend: Backend, contest: ContestSetup | null, score: ContestView | null, header: () => CabrilloHeader): BoardState {
  const [board, setBoard] = useState(() => readBoard(localStorage))
  const [said, setSaid] = useState("")
  const [busy, setBusy] = useState(false)
  // A practice window shares this page's storage and never posts.
  const on = !backend.practice && boardOn(board, contest)
  const now = useRef({ contest, score, header, board })
  now.current = { contest, score, header, board }
  const taken = useRef("")
  const working = useRef(false)
  const change = useCallback((part: Partial<Board>) => {
    const next = { ...now.current.board, ...part }
    now.current.board = next
    saveBoard(localStorage, next)
    setBoard(next)
  }, [])
  const post = useCallback(async (always: boolean) => {
    const { contest, score, header, board } = now.current
    const mark = boardMark(score)
    if (!contest || working.current) return
    if (!mark) return setSaid("The score goes out after the first contact")
    if (!always && taken.current === `${boardKey(contest)} ${mark}`) return
    working.current = true
    setBusy(true)
    const at = `${new Date().toISOString().slice(11, 16)} UTC`
    try {
      const done = await backend.postScore(contest, header(), board.names[contest.id] ?? "", board.user)
      if (done.ok) taken.current = `${boardKey(contest)} ${mark}`
      if (done.stop && boardOn(now.current.board, contest)) change({ on: "" })
      setSaid(`${at}: ${done.said}${done.stop ? ". Posting is off" : ""}`)
    } catch (e) {
      // Something is missing here, which stays so until the operator changes it.
      if (boardOn(now.current.board, contest)) change({ on: "" })
      setSaid(`Posting stopped: ${e}`)
    } finally {
      working.current = false
      setBusy(false)
    }
  }, [backend, change])
  const key = boardKey(contest)
  useEffect(() => {
    if (!on) return
    // The score is counted a moment after the window opens.
    const first = setTimeout(() => void post(false), 3_000)
    const timer = setInterval(() => void post(false), BOARD_EVERY_MS)
    return () => {
      clearTimeout(first)
      clearInterval(timer)
    }
  }, [on, key, post])
  return { board, on, said, busy, change, post: () => void post(true) }
}

/** The part of the Contest dialog about the scoreboard. */
export function ScoreboardPart({ backend, contest, state, field, name, call, onKeep }: {
  backend: Backend
  contest: ContestSetup
  state: BoardState
  field: string
  /** The contest's name in the Cabrillo file. */
  name: string
  /** The station's call. */
  call: string
  /** Keep the Cabrillo categories, which go out too. */
  onKeep: () => void
}) {
  const { board, on, change } = state
  const [password, setPassword] = useState("")
  const [said, setSaid] = useState("")
  const label = "flex flex-col gap-1 text-xs text-muted"
  const keep = (secret: string | null) =>
    backend.setScoreboardPassword(secret).then(
      () => {
        setPassword("")
        setSaid(secret === null ? "The password was removed" : "The password is saved in this computer's password store")
      },
      (e) => setSaid(String(e)),
    )
  return (
    <section aria-label="Live scoreboard" className="flex flex-col gap-2 border-t border-line pt-3">
      <h3 className="text-sm font-medium">Live scoreboard</h3>
      <p className="text-xs text-muted">
        Shows your score to everyone on contestonlinescore.com, every five minutes while it changes. It is off until you turn it on for this contest.
        It sends your call, the operators' calls, the categories above, club, location, country, zones and four-character grid, and how many contacts,
        points and multipliers you have on each band. No contact, name or address is sent. Turn it on at one computer only, and check that the sponsor allows it.
      </p>
      <div className="grid grid-cols-2 gap-2">
        <label className={label}>
          Call of your account there
          <input name="board-user" className={`${field} uppercase`} placeholder={call} value={board.user} onChange={(e) => change({ user: e.target.value.toUpperCase() })} />
        </label>
        <label className={label}>
          Contest's name there, if it differs
          <input name="board-name" className={field} placeholder={name} title="The scoreboard lists the names it takes under Help, Contests, as Contest ID"
            value={board.names[contest.id] ?? ""} onChange={(e) => change({ names: { ...board.names, [contest.id]: e.target.value } })} />
        </label>
        <label className={label}>
          Password
          <input name="board-password" type="password" autoComplete="off" className={field} value={password} onChange={(e) => setPassword(e.target.value)} />
        </label>
        <div className="flex flex-wrap items-end gap-2">
          <Button size="sm" variant="outline" disabled={!password} onClick={() => keep(password)}>Save password</Button>
          <Button size="sm" variant="ghost" onClick={() => { change({ on: "" }); void keep(null) }}>Remove password</Button>
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <Button size="sm" variant={on ? "default" : "outline"} aria-pressed={on} onClick={() => {
          onKeep()
          change({ on: on ? "" : boardKey(contest), user: board.user || call })
        }}>
          {on ? "Posting this contest" : "Post this contest"}
        </Button>
        {on && <Button size="sm" variant="outline" disabled={state.busy} onClick={() => { onKeep(); state.post() }}>Post now</Button>}
        <span role="status" className="text-muted">{said || state.said}</span>
      </div>
    </section>
  )
}
