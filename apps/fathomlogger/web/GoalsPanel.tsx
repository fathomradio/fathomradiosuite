import { Button, cn } from "@fathom/ui"
import { useEffect, useMemo, useState } from "react"

import type { AwardSlots, Backend, QslSource, SlotAward } from "./api.ts"
import { BANDS } from "./bandmap.ts"
import { addGoal, goalName, listOf, MODES, progressOf, readGoals, saveGoals, STATES, TARGETS, type Goal } from "./goals.ts"
import { SLOT_AWARDS } from "./slots.ts"

/** The goals the operator follows, and how far each one is. */
export function GoalsPanel({ backend, sources, logged, field, onGoals, report }: {
  backend: Backend
  sources: QslSource[]
  logged: number
  /** The input style the rest of the window uses. */
  field: string
  /** Told when the goals change. */
  onGoals: (goals: Goal[]) => void
  report: (problem: string) => void
}) {
  const [goals, setGoalsNow] = useState(() => readGoals(localStorage))
  const [lists, setLists] = useState<Record<string, AwardSlots>>({})
  const [award, setAward] = useState<SlotAward>("dxcc")
  const [band, setBand] = useState("")
  const [mode, setMode] = useState<Goal["mode"]>("")
  const [target, setTarget] = useState(String(TARGETS.dxcc))
  const setGoals = (next: Goal[]) => {
    saveGoals(localStorage, next)
    setGoalsNow(next)
    onGoals(next)
  }
  // Each list is counted once, however many goals use it.
  const wanted = useMemo(() => [...new Set(goals.filter((g) => !g.paused).map(listOf))].sort().join(","), [goals])
  useEffect(() => {
    let live = true
    for (const each of wanted.split(",").filter(Boolean)) {
      const [list, mode] = each.split(" ") as [SlotAward, Goal["mode"]]
      backend.awardSlots(list, sources, mode).then(
        (list) => live && setLists((now) => ({ ...now, [each]: list })),
        (e) => live && report(String(e)),
      )
    }
    return () => { live = false }
  }, [backend, sources, logged, wanted, report])

  const count = Number(target)
  const good = Number.isInteger(count) && count >= 1 && count <= 99_999
  return (
    <>
      {goals.length === 0 && <p className="text-muted">No goals yet. Add one below, such as 100 entities, or 50 states on 20M.</p>}
      <ul aria-label="Award goals" className="flex flex-col gap-2">
        {goals.map((goal, i) => {
          const name = goalName(goal)
          const list = lists[listOf(goal)]
          const now = !goal.paused && list ? progressOf(goal, list) : null
          return (
            <li key={name} className={cn("rounded border border-line px-3 py-2", goal.paused && "text-muted")}>
              <div className="flex flex-wrap items-center gap-2">
                <span className="flex-1 font-medium">{name}</span>
                <span>{goal.paused ? "Paused" : now ? STATES[now.state] : "Counting…"}</span>
                <Button size="sm" variant="ghost" aria-label={`${goal.paused ? "Resume" : "Pause"} ${name}`} onClick={() => setGoals(goals.map((g, n) => (n === i ? { ...g, paused: !g.paused } : g)))}>{goal.paused ? "Resume" : "Pause"}</Button>
                <Button size="sm" variant="ghost" aria-label={`Remove ${name}`} onClick={(e) => {
                  // The button goes away. The dialog keeps the keyboard.
                  e.currentTarget.closest<HTMLElement>("[role=dialog]")?.focus()
                  setGoals(goals.filter((_, n) => n !== i))
                }}>Remove</Button>
              </div>
              {now && (
                <>
                  <progress className="h-2 w-full" aria-label={`${name}, confirmed`} max={goal.target} value={Math.min(now.confirmed.length, goal.target)} />
                  <p className="text-xs text-muted">{now.confirmed.length} confirmed, {now.worked.length} worked, of {goal.target}</p>
                  {now.worked.length > 0 && (
                    <details className="text-xs">
                      <summary>What counts</summary>
                      <p className="max-h-32 overflow-auto">{now.worked.map((w) => (now.confirmed.includes(w) ? `${w} ✓` : w)).join(" · ")}</p>
                      <p className="text-muted">✓ is confirmed.</p>
                    </details>
                  )}
                </>
              )}
            </li>
          )
        })}
      </ul>
      <form aria-label="Add a goal" className="flex flex-wrap items-end gap-2" onSubmit={(e) => {
        e.preventDefault()
        if (good) setGoals(addGoal(goals, { award, band, mode, target: count, paused: false }))
      }}>
        <label className="flex flex-col gap-1 text-xs text-muted">Count
          <select className={field} value={award} onChange={(e) => {
            const next = e.target.value as SlotAward
            setAward(next)
            setTarget(String(TARGETS[next]))
          }}>
            {SLOT_AWARDS.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
          </select>
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">Band
          <select className={field} value={band} onChange={(e) => setBand(e.target.value)}>
            <option value="">All together</option>
            {Object.keys(BANDS).map((b) => <option key={b}>{b}</option>)}
          </select>
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">Mode
          <select className={field} value={mode} onChange={(e) => setMode(e.target.value as Goal["mode"])}>
            <option value="">All together</option>
            {MODES.map((m) => <option key={m}>{m}</option>)}
          </select>
        </label>
        <label className="flex flex-col gap-1 text-xs text-muted">How many
          <input className={cn(field, "w-24")} inputMode="numeric" value={target} onChange={(e) => setTarget(e.target.value)} />
        </label>
        <Button size="sm" type="submit" disabled={!good}>Add goal</Button>
      </form>
      <p className="text-xs text-muted">A goal counts the confirmations chosen above. It is not an application, and the sponsor's own rules decide. Antarctica does not count toward continents. Spots say which goals they would bring closer, unless you turn Award goals off in the spot rules.</p>
    </>
  )
}
