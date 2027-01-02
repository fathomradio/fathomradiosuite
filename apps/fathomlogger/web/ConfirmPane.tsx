import { useEffect, useState } from "react"

import type { AwardRow, Backend, QslSource, TargetView } from "./api.ts"

/** How far confirmation has come, and what waits to be sent. `at` is anything that changes with the log. */
export function ConfirmPane({ backend, sources, at }: { backend: Pick<Backend, "awards" | "syncStatus">; sources: QslSource[]; at: unknown }) {
  const [rows, setRows] = useState<AwardRow[]>([])
  const [targets, setTargets] = useState<TargetView[]>([])
  const [problem, setProblem] = useState("")
  const policy = sources.join(",")
  useEffect(() => {
    let live = true
    const look = () => Promise.all([backend.awards(sources), backend.syncStatus()]).then(([board, sync]) => {
      if (!live) return
      setRows(board.rows.filter((r) => r.worked > 0))
      setTargets(sync.filter((t) => t.on))
      setProblem("")
    }, (e) => live && setProblem(String(e)))
    void look()
    // A service may take a contact while nothing is logged.
    const every = setInterval(look, 60_000)
    return () => { live = false; clearInterval(every) }
  }, [backend, policy, at])
  return (
    <div className="flex flex-col gap-3 p-2 text-xs">
      {problem && <p role="alert" className="text-amber">{problem}</p>}
      {rows.length === 0 ? <p className="text-muted">No contacts yet that count toward an award.</p> : (
        <ul aria-label="Confirmed of worked">
          {rows.map((r) => {
            const done = r.confirmed ?? 0
            return (
              <li key={r.name} className="py-1">
                <span className="flex justify-between gap-2"><span>{r.name}</span><span className="tabular-nums text-muted">{r.confirmed === null ? `${r.worked} worked` : `${done} of ${r.worked} confirmed`}</span></span>
                {r.confirmed !== null && <span aria-hidden className="mt-0.5 block h-1 bg-line"><span className="block h-1 bg-foam" style={{ width: `${(100 * done) / r.worked}%` }} /></span>}
              </li>
            )
          })}
        </ul>
      )}
      {targets.length === 0 ? <p className="text-muted">Contacts are not sent to any service.</p> : (
        <ul aria-label="Sent to services">
          {targets.map((t) => (
            <li key={t.target} className="flex justify-between gap-2 py-0.5">
              <span>{t.name}</span>
              <span className={t.failed + t.conflicts > 0 ? "text-amber" : "text-muted"}>{[`${t.sent} sent`, t.waiting > 0 && `${t.waiting} waiting`, t.failed > 0 && `${t.failed} refused`, t.conflicts > 0 && `${t.conflicts} to look at`].filter(Boolean).join(", ")}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
