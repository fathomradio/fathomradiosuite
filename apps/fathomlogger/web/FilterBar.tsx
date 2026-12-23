import { cn } from "@fathom/ui"
import { useEffect, useState } from "react"

import type { AwardSlot, Backend } from "./api.ts"
import { BANDS } from "./bandmap.ts"
import { filterOf, withFilter, type FilterKey } from "./filters.ts"

const TEXTS: [FilterKey, string, string][] = [
  ["call", "Call", "K1*"],
  ["grid", "Grid starts with", "FN31"],
  ["state", "State", "CT"],
  ["county", "County", "Hartford"],
  ["park", "Park", "US-9998"],
  ["summit", "Summit", "W1/AA-001"],
]

/** Controls that write the search words for the log. */
export function FilterBar({ backend, query, field, onQuery }: { backend: Backend; query: string; field: string; onQuery: (next: string) => void }) {
  const [entities, setEntities] = useState<AwardSlot[]>([])
  const [problem, setProblem] = useState("")
  useEffect(() => {
    let live = true
    backend.awardSlots("dxcc", []).then(
      (list) => live && setEntities(list.slots.filter((s) => s.worked).sort((a, b) => a.name.localeCompare(b.name))),
      (e) => live && setProblem(String(e)),
    )
    return () => { live = false }
  }, [backend])
  const of = (key: FilterKey) => filterOf(query, key)
  const set = (key: FilterKey, value: string) => onQuery(withFilter(query, key, value))
  const small = "flex flex-col gap-0.5 text-xs text-muted"
  const pick = (key: FilterKey, label: string, options: [string, string][]) => {
    const now = of(key)
    const known = options.some(([v]) => v.toUpperCase() === now.toUpperCase())
    return (
      <label className={small}>{label}
        <select className={field} value={options.find(([v]) => v.toUpperCase() === now.toUpperCase())?.[0] ?? now} onChange={(e) => set(key, e.target.value)}>
          <option value="">Any</option>
          {/* One typed in the search box stays a choice. */}
          {now && !known && <option value={now}>{now}</option>}
          {options.map(([value, text]) => <option key={value} value={value}>{text}</option>)}
        </select>
      </label>
    )
  }
  return (
    <div role="group" aria-label="Filters" className="flex flex-wrap items-end gap-2">
      {TEXTS.map(([key, label, example]) => (
        <label key={key} className={small}>{label}
          <input className={cn(field, "w-28")} placeholder={example} autoComplete="off" spellCheck={false} value={of(key)} onChange={(e) => set(key, e.target.value)} />
        </label>
      ))}
      {pick("band", "Band", Object.keys(BANDS).map((b) => [b, b]))}
      {pick("mode", "Mode", [["CW", "CW"], ["phone", "Phone"], ["digital", "Digital"], ["FT8", "FT8"], ["FT4", "FT4"], ["RTTY", "RTTY"], ["SSB", "SSB"], ["FM", "FM"]])}
      {pick("confirmed", "Confirmed", [["yes", "Yes"], ["no", "No"], ["card", "By card"], ["lotw", "By LoTW"], ["eqsl", "By eQSL"], ["wanted", "Not yet, and wanted"]])}
      {pick("cont", "Continent", [["AF", "Africa"], ["AN", "Antarctica"], ["AS", "Asia"], ["EU", "Europe"], ["NA", "North America"], ["OC", "Oceania"], ["SA", "South America"]])}
      {pick("cqz", "CQ zone", Array.from({ length: 40 }, (_, i) => [`${i + 1}`, `${i + 1}`]))}
      {pick("dxcc", "Entity", entities.map((e) => [e.key, e.name]))}
      <label className="flex items-center gap-1 py-1 text-xs text-muted">
        <input type="checkbox" checked={of("date").toLowerCase() === "today"} onChange={(e) => set("date", e.target.checked ? "today" : "")} />
        Today, UTC
      </label>
      {problem && <p role="alert" className="text-xs text-amber">{problem}</p>}
    </div>
  )
}
