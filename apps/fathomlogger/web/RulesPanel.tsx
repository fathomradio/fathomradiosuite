import { Button, cn } from "@fathom/ui"
import { useState } from "react"

import type { SpotRow } from "./bus.ts"
import { addIgnore, audioRange, BACKED, MAX_DT, FROM, HUNT_KINDS, HUNT_SCOPES, IGNORE_FIELDS, ignoreChoices, LOTW_DAYS, NEW_WATCH, ONLY, SPOT_MINUTES, WATCH_FIELDS, WATCH_HOW, watchLabel, watchProblem, type Ignore, type RuleSet, type Watch } from "./rules.ts"

const nameOf = (list: readonly (readonly [string, string])[], value: string) => list.find(([v]) => v === value)?.[1] ?? value

/** What to hunt, watch and ignore. Every change applies at once. */
export function RulesPanel({ rules, spot, field, onChange }: {
  rules: RuleSet
  /** The spot selected in the list, for one-click rules. */
  spot: SpotRow | null
  /** The input style the rest of the window uses. */
  field: string
  onChange: (next: RuleSet) => void
}) {
  const [draft, setDraft] = useState<Watch>(NEW_WATCH)
  /** The watch in the form, when it changes one in the list. */
  const [editing, setEditing] = useState<number | null>(null)
  const [problem, setProblem] = useState("")
  const [ignore, setIgnore] = useState<Ignore>({ field: "call", text: "" })
  const [copied, setCopied] = useState("")
  const { hunt } = rules
  // One end alone is not a range yet, so the form keeps what is typed.
  const [audio, setAudio] = useState<[string, string]>(rules.audio ? [String(rules.audio[0]), String(rules.audio[1])] : ["", ""])
  const setRange = (low: string, high: string) => {
    setAudio([low, high])
    onChange({ ...rules, audio: low === "" && high === "" ? null : audioRange([Number(low || 0), Number(high || 6000)]) })
  }
  const copy = (text: string) =>
    navigator.clipboard.writeText(text).then(() => setCopied(`Copied ${text}`), () => setCopied("The system did not allow copying"))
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
            <Button size="sm" variant="outline" onClick={() => onChange({ ...rules, watch: [...rules.watch, { ...NEW_WATCH, field: "spotter", text: spot.reporter }] })}>Watch spotter {spot.reporter}</Button>
            <Button size="sm" variant="ghost" onClick={() => void copy(spot.call)}>Copy {spot.call}</Button>
            <Button size="sm" variant="ghost" onClick={() => void copy(spot.reporter)}>Copy spotter</Button>
            {ignoreChoices(spot).map((i) => (
              <Button key={i.field} size="sm" variant="ghost" onClick={() => onChange(addIgnore(rules, i))}>
                Ignore {i.field === "call" ? "" : `${nameOf(IGNORE_FIELDS, i.field)} `}{i.text}
              </Button>
            ))}
          </div>
          <p role="status" className="min-h-4 text-xs text-muted">{copied}</p>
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
          <label className="flex items-center gap-1"><input type="checkbox" checked={rules.hideContest} onChange={(e) => onChange({ ...rules, hideContest: e.target.checked })} /> Hide contest stations</label>
          <label>Reported by <select className={field} title="Your own receiver counts as two stations, and a call from your log as one more" value={rules.trust} onChange={(e) => onChange({ ...rules, trust: e.target.value as RuleSet["trust"] })}>{options(BACKED)}</select></label>
          <label>From <select className={field} value={rules.from} onChange={(e) => onChange({ ...rules, from: e.target.value as RuleSet["from"] })}>{options(FROM)}</select></label>
        </div>
        <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1">
          <label>Decodes at least <input type="number" min={-40} max={40} className={cn(field, "w-16")} placeholder="any" value={rules.minDb ?? ""} onChange={(e) => onChange({ ...rules, minDb: e.target.value === "" ? null : Math.max(-40, Math.min(40, Math.round(Number(e.target.value)))) })} /> dB</label>
          <label>Time error <select className={field} value={rules.maxDt} onChange={(e) => onChange({ ...rules, maxDt: Number(e.target.value) })}>
            {MAX_DT.map((m) => <option key={m} value={m}>{m ? `up to ${m} s` : "any"}</option>)}
          </select></label>
          <span className="flex items-center gap-1">Audio
            <input type="number" aria-label="Lowest audio frequency" min={0} max={6000} step={50} className={cn(field, "w-20")} placeholder="any" value={audio[0]} onChange={(e) => setRange(e.target.value, audio[1])} />
            to <input type="number" aria-label="Highest audio frequency" min={0} max={6000} step={50} className={cn(field, "w-20")} placeholder="any" value={audio[1]} onChange={(e) => setRange(audio[0], e.target.value)} /> Hz</span>
        </div>
        <fieldset className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1">
          <legend className="sr-only">Only stations that are</legend>
          <span aria-hidden>Only:</span>
          {ONLY.map(([only, label]) => (
            <label key={only} className="flex items-center gap-1">
              <input type="checkbox" checked={rules.only.includes(only)} onChange={(e) => onChange({ ...rules, only: ONLY.map(([o]) => o).filter((o) => (o === only ? e.target.checked : rules.only.includes(o))) })} />
              {label}
            </label>
          ))}
          {rules.only.includes("lotw") && (
            <label>last upload <select className={field} value={rules.lotwDays} onChange={(e) => onChange({ ...rules, lotwDays: Number(e.target.value) })}>
              {LOTW_DAYS.map((d) => <option key={d} value={d}>{d ? `within ${d} days` : "at any time"}</option>)}
            </select></label>
          )}
          {rules.only.includes("cq") && (
            <label className="flex items-center gap-1">
              <input type="checkbox" checked={rules.closing} onChange={(e) => onChange({ ...rules, closing: e.target.checked })} />
              73 counts as CQ
            </label>
          )}
        </fieldset>
        {rules.from !== "" && <p className="mt-1 text-xs text-muted">Your entity comes from your call and the country file. Without both, every station is shown.</p>}
        {rules.only.some((o) => o === "lotw" || o === "eqsl" || o === "oqrs") && <p className="mt-1 text-xs text-muted">Who uses what comes from the lists in Settings. Without the list, only watched stations and new parks and summits are shown.</p>}
        {rules.only.includes("heardme") && <p className="mt-1 text-xs text-muted">Heard me: the station reported your call on the same band in the last hour, to PSK Reporter or in a spot. Ask PSK Reporter in Activity.</p>}
        {(rules.only.length > 0 || rules.from !== "") && <p className="mt-1 text-xs text-muted">Watched stations and parks and summits never worked are shown as well. A contest CQ does not count as calling CQ.</p>}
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
        {hunt.kinds.some((k) => k.startsWith("marathon")) && <p className="mt-2 text-xs text-muted">The marathon counts 160 to 6 m together, worked since January 1 UTC.</p>}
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
        <p className="mt-2 text-xs text-muted">A watched station is shown even when its entity, zone, grid or spotter is ignored. The station in the entry line, one that calls you and one a decoder is set to are always shown. Entities, continents and zones need a country file. A spotter's are where the call belongs, not where the receiver is.</p>
      </section>
    </div>
  )
}
