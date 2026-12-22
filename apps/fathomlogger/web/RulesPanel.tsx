import { Button, cn } from "@fathom/ui"
import { useState } from "react"

import type { SpotRow } from "./bus.ts"
import { addIgnore, HUNT_KINDS, HUNT_SCOPES, IGNORE_FIELDS, ignoreChoices, SPOT_MINUTES, WATCH_FIELDS, WATCH_HOW, watchLabel, watchProblem, type Ignore, type Rules, type Watch } from "./rules.ts"

const NEW_WATCH: Watch = { name: "", field: "call", how: "is", text: "", until: "", on: true }
const nameOf = (list: readonly (readonly [string, string])[], value: string) => list.find(([v]) => v === value)?.[1] ?? value

/** What to hunt, watch and ignore. Every change applies at once. */
export function RulesPanel({ rules, spot, field, onChange }: {
  rules: Rules
  /** The spot selected in the list, for one-click rules. */
  spot: SpotRow | null
  /** The input style the rest of the window uses. */
  field: string
  onChange: (next: Rules) => void
}) {
  const [draft, setDraft] = useState<Watch>(NEW_WATCH)
  /** The watch in the form, when it changes one in the list. */
  const [editing, setEditing] = useState<number | null>(null)
  const [problem, setProblem] = useState("")
  const [ignore, setIgnore] = useState<Ignore>({ field: "call", text: "" })
  const { hunt } = rules
  const setWatch = (index: number, next: Watch | null) =>
    onChange({ ...rules, watch: rules.watch.flatMap((w, i) => (i !== index ? [w] : next ? [next] : [])) })
  const addWatch = () => {
    const wrong = watchProblem(draft)
    setProblem(wrong ?? "")
    if (wrong) return
    const next = { ...draft, name: draft.name.trim() }
    if (editing === null) onChange({ ...rules, watch: [...rules.watch, next] })
    else setWatch(editing, next)
    leave()
  }
  const leave = () => {
    setEditing(null)
    setProblem("")
    setDraft(NEW_WATCH)
  }
  const options = (list: readonly (readonly [string, string])[]) => list.map(([value, label]) => <option key={value} value={value}>{label}</option>)

  return (
    <div className="max-h-[70vh] overflow-auto text-sm">
      {spot && (
        <section aria-label="Selected spot" className="mb-5">
          <h3 className="mb-2 font-medium">Selected: <span className="font-mono">{spot.call}</span></h3>
          <div className="flex flex-wrap gap-2">
            <Button size="sm" variant="outline" onClick={() => onChange({ ...rules, watch: [...rules.watch, { ...NEW_WATCH, text: spot.call }] })}>Watch {spot.call}</Button>
            {ignoreChoices(spot).map((i) => (
              <Button key={i.field} size="sm" variant="ghost" onClick={() => onChange(addIgnore(rules, i))}>
                Ignore {i.field === "call" ? "" : `${nameOf(IGNORE_FIELDS, i.field)} `}{i.text}
              </Button>
            ))}
          </div>
        </section>
      )}

      <section aria-label="Show" className="mb-5">
        <h3 className="mb-2 font-medium">Show</h3>
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
          <label>Spots stay <select className={field} value={rules.minutes} onChange={(e) => onChange({ ...rules, minutes: Number(e.target.value) })}>
            {SPOT_MINUTES.map((m) => <option key={m} value={m}>{m} {m === 1 ? "minute" : "minutes"}</option>)}
          </select></label>
          <label className="flex items-center gap-1"><input type="checkbox" checked={rules.hideOwn} onChange={(e) => onChange({ ...rules, hideOwn: e.target.checked })} /> Hide spots of my call</label>
          <label className="flex items-center gap-1"><input type="checkbox" checked={rules.hideBeacons} onChange={(e) => onChange({ ...rules, hideBeacons: e.target.checked })} /> Hide beacons</label>
        </div>
      </section>

      <section aria-label="Hunt" className="mb-5">
        <h3 className="mb-2 font-medium">Hunt</h3>
        <div className="mb-2 flex flex-wrap items-center gap-3">
          <label>Count <select className={field} value={hunt.scope} onChange={(e) => onChange({ ...rules, hunt: { ...hunt, scope: e.target.value as typeof hunt.scope } })}>{options(HUNT_SCOPES)}</select></label>
          <label>Until <select className={field} value={hunt.confirmed ? "confirmed" : "worked"} onChange={(e) => onChange({ ...rules, hunt: { ...hunt, confirmed: e.target.value === "confirmed" } })}>
            <option value="worked">worked</option>
            <option value="confirmed">confirmed</option>
          </select></label>
        </div>
        <div className="flex flex-wrap gap-x-4 gap-y-1">
          {HUNT_KINDS.map(([kind, label]) => (
            <label key={kind} className="flex items-center gap-1">
              <input type="checkbox" checked={hunt.kinds.includes(kind)} onChange={(e) => onChange({
                ...rules, hunt: { ...hunt, kinds: HUNT_KINDS.map(([k]) => k).filter((k) => (k === kind ? e.target.checked : hunt.kinds.includes(k))) },
              })} />
              {label}
            </label>
          ))}
        </div>
        {hunt.confirmed && <p className="mt-2 text-xs text-muted">The confirmation sources chosen in Awards count.</p>}
      </section>

      <section aria-label="Watch" className="mb-5">
        <h3 className="mb-2 font-medium">Watch</h3>
        <ul className="mb-2">
          {rules.watch.map((w, i) => (
            <li key={i} className="flex items-center gap-2 py-1">
              <label className="flex min-w-0 flex-1 items-center gap-2">
                <input type="checkbox" checked={w.on} onChange={(e) => setWatch(i, { ...w, on: e.target.checked })} />
                <span className={cn("min-w-0 break-words", !w.on && "text-muted")}>
                  {w.name && <span className="font-medium">{w.name}: </span>}
                  {nameOf(WATCH_FIELDS, w.field)} {nameOf(WATCH_HOW, w.how)} <span className="font-mono">{w.text}</span>
                  {w.until && ` until ${w.until} UTC`}
                </span>
              </label>
              <Button size="sm" variant="ghost" aria-label={`Edit the watch ${watchLabel(w)}`} onClick={() => {
                setEditing(i)
                setDraft(w)
              }}>Edit</Button>
              <Button size="sm" variant="ghost" aria-label={`Remove the watch ${watchLabel(w)}`} onClick={() => {
                setWatch(i, null)
                // The form would point at another watch.
                if (editing !== null) leave()
              }}>Remove</Button>
            </li>
          ))}
        </ul>
        <form className="flex flex-wrap items-center gap-2" onSubmit={(e) => { e.preventDefault(); addWatch() }}>
          <select aria-label="Watch for" className={field} value={draft.field} onChange={(e) => setDraft({ ...draft, field: e.target.value as Watch["field"] })}>{options(WATCH_FIELDS)}</select>
          <select aria-label="How it matches" className={field} value={draft.how} onChange={(e) => setDraft({ ...draft, how: e.target.value as Watch["how"] })}>{options(WATCH_HOW)}</select>
          <input aria-label="Text to match" className={cn(field, "w-36")} maxLength={100} value={draft.text} onChange={(e) => setDraft({ ...draft, text: e.target.value })} />
          <input aria-label="Name (optional)" placeholder="Name (optional)" className={cn(field, "w-36 font-sans")} maxLength={40} value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          <label className="flex items-center gap-1">Last UTC day <input type="date" className={field} value={draft.until} onChange={(e) => setDraft({ ...draft, until: e.target.value })} /></label>
          <Button size="sm" type="submit">{editing === null ? "Add watch" : "Save watch"}</Button>
          {editing !== null && <Button size="sm" type="button" variant="ghost" onClick={leave}>Cancel</Button>}
        </form>
        {problem && <p role="alert" className="mt-1 text-amber">{problem}</p>}
      </section>

      <section aria-label="Ignore">
        <div className="mb-2 flex items-center justify-between">
          <h3 className="font-medium">Ignore</h3>
          {rules.ignore.length > 1 && <Button size="sm" variant="ghost" onClick={() => onChange({ ...rules, ignore: [] })}>Remove all</Button>}
        </div>
        <ul className="mb-2 flex flex-wrap gap-2">
          {rules.ignore.map((i) => (
            <li key={`${i.field} ${i.text}`} className="flex items-center gap-1 rounded border border-line pl-2">
              {nameOf(IGNORE_FIELDS, i.field)} <span className="font-mono">{i.text}</span>
              <Button size="sm" variant="ghost" aria-label={`Stop ignoring ${i.text}`} onClick={() => onChange({ ...rules, ignore: rules.ignore.filter((other) => other !== i) })}>×</Button>
            </li>
          ))}
        </ul>
        <form className="flex flex-wrap items-center gap-2" onSubmit={(e) => {
          e.preventDefault()
          if (!ignore.text.trim()) return
          onChange(addIgnore(rules, ignore))
          setIgnore({ ...ignore, text: "" })
        }}>
          <select aria-label="Ignore by" className={field} value={ignore.field} onChange={(e) => setIgnore({ ...ignore, field: e.target.value as Ignore["field"] })}>{options(IGNORE_FIELDS)}</select>
          <input aria-label="What to ignore" className={cn(field, "w-40")} maxLength={60} value={ignore.text} onChange={(e) => setIgnore({ ...ignore, text: e.target.value })} />
          <Button size="sm" type="submit">Ignore</Button>
        </form>
        <p className="mt-2 text-xs text-muted">A watched station is shown even when its entity, zone, grid or spotter is ignored. The station in the entry line is always shown. Entities, continents and zones need a country file. A spotter's are where the call belongs, not where the receiver is.</p>
      </section>
    </div>
  )
}
