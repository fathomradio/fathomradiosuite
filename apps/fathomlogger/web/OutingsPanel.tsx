import { Button } from "@fathom/ui"
import { useEffect, useState } from "react"

import type { Backend, Outing } from "./api.ts"
import { outingKey, places, records, typedGoal, type OutingGoal } from "./outings.ts"

/** Every activation in the log, its records, and a file for each. */
export function OutingsPanel({ backend, field, goal, onGoal }: { backend: Backend; field: string; goal: OutingGoal; onGoal: (goal: OutingGoal) => void }) {
  const [all, setAll] = useState<Outing[] | null>(null)
  const [keep, setKeep] = useState<ReadonlySet<string>>(new Set())
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null)
  useEffect(() => {
    let live = true
    backend.outings().then(
      (found) => live && setAll(found),
      (e) => live && setSaid({ ok: false, text: String(e) }),
    )
    return () => {
      live = false
    }
  }, [backend])
  const chosen = (all ?? []).filter((o) => keep.has(outingKey(o)))
  const save = async () => {
    try {
      const text = await backend.exportOutings(chosen.map(({ date, reference, call }) => ({ date, reference, call })))
      if (text) setSaid({ ok: true, text })
    } catch (e) {
      setSaid({ ok: false, text: String(e) })
    }
  }
  const box = (key: string, on: boolean) => setKeep((now) => {
    const next = new Set(now)
    if (on) next.add(key)
    else next.delete(key)
    return next
  })
  return (
    <div className="flex flex-col gap-3 text-sm">
      <p className="text-muted">One line for each park or summit you logged from, UTC day and station call. A repeat of a station on the same band and mode is not counted. Whether a program gives credit is for the program to say.</p>
      <div className="flex flex-wrap items-end gap-3">
        {([["park", "Contacts you want from a park"], ["summit", "Contacts you want from a summit"]] as const).map(([kind, label]) => (
          <label key={kind} className="flex flex-col gap-1 text-xs text-muted">
            {label}
            <input inputMode="numeric" placeholder="none" className={`${field} w-24`} defaultValue={goal[kind] ?? ""} onChange={(e) => onGoal({ ...goal, [kind]: typedGoal(e.target.value) })} />
          </label>
        ))}
        <p className="text-xs text-muted">The program&apos;s own rules say how many it needs.</p>
      </div>
      {all && !all.length && <p role="status">No contacts from a park or summit of yours in the log. Set where you are in the profile.</p>}
      {all && all.length > 0 && (
        <>
          <dl aria-label="Activation records" className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
            {records(all).map(({ what, value, outing }) => (
              <div key={what} className="contents">
                <dt className="text-muted">{what}</dt>
                <dd><span className="font-mono">{value}</span> at {outing.reference}, {outing.date}</dd>
              </div>
            ))}
          </dl>
          <div className="max-h-[40vh] overflow-auto">
            <table aria-label="Activations" className="w-full text-left">
              <thead className="text-xs text-muted">
                <tr>
                  {["File", "UTC day", "Place", "Call", "Counted", "Logged", "Stations", "Other activators", "Best hour", "Bands", "Modes", "UTC"].map((h) => (
                    <th key={h} className="px-1 font-normal">{h}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {all.map((o) => {
                  const key = outingKey(o)
                  return (
                    <tr key={key}>
                      <td className="px-1"><input type="checkbox" aria-label={`File for ${key}`} checked={keep.has(key)} onChange={(e) => box(key, e.target.checked)} /></td>
                      <td className="whitespace-nowrap px-1 font-mono">{o.date}</td>
                      <td className="px-1"><span className="font-mono">{o.reference}</span> {o.name && <span className="text-xs text-muted">{o.name}</span>}</td>
                      <td className="px-1 font-mono">{o.call || "not named"}</td>
                      <td className="px-1 font-mono">{o.counted}</td>
                      <td className="px-1 font-mono">{o.contacts}</td>
                      <td className="px-1 font-mono">{o.stations}</td>
                      <td className="px-1 font-mono">{o.both}</td>
                      <td className="px-1 font-mono">{o.bestHour}</td>
                      <td className="px-1 text-xs">{o.bands.join(" ")}</td>
                      <td className="px-1 text-xs">{o.modes.join(" ")}</td>
                      <td className="whitespace-nowrap px-1 font-mono text-xs">{o.first}–{o.last}</td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
          <Button size="sm" className="self-start" disabled={!chosen.length} onClick={() => void save()}>Save {chosen.length === 1 ? "1 file" : `${chosen.length} files`}…</Button>
          <details>
            <summary className="cursor-pointer">Places, {places(all).length}</summary>
            <ul aria-label="Places activated" className="mt-1 flex max-h-[25vh] flex-col gap-1 overflow-auto">
              {places(all).map((p) => (
                <li key={p.reference}><span className="font-mono">{p.reference}</span> {p.name} <span className="text-muted">{p.days === 1 ? "1 day" : `${p.days} days`}, {p.contacts} counted, last {p.last}</span></li>
              ))}
            </ul>
          </details>
        </>
      )}
      {said && (said.ok ? <p role="status" className="whitespace-pre-line">{said.text}</p> : <p role="alert" className="text-amber">{said.text}</p>)}
    </div>
  )
}
