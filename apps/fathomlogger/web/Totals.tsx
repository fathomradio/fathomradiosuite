import type { LatLon } from "@fathom/map/geo"
import { Button } from "@fathom/ui"
import type { Units } from "@fathom/ui/units"

import type { SpotRow } from "./bus.ts"
import { Flag } from "./Flag.tsx"
import { counted, heardCalls, heardEntities, lastText, type LogTotals } from "./heardlist.ts"

/** Totals that open what they count, and what the log is held to now. */
export function Totals({ log, spots, query, home, units, onLast, onLog, onEntities, onHeard, onHeardEntities, onAll }: {
  log: LogTotals | null
  spots: SpotRow[]
  /** What the log below is searched for, or empty. */
  query: string
  home: LatLon | null
  units: Units
  onLast: (id: number) => void
  onLog: (query: string) => void
  onEntities: () => void
  onHeard: () => void
  onHeardEntities: () => void
  onAll: () => void
}) {
  const one = (text: string, title: string, go: () => void) => <Button size="sm" variant="ghost" className="h-6 px-1.5 text-xs tabular-nums" title={title} onClick={go}>{text}</Button>
  const entities = heardEntities(spots).length
  return (
    <div role="group" aria-label="Totals" className="flex flex-wrap items-center gap-x-1 border-b border-line px-2 py-0.5 text-xs">
      {log && (
        <>
          <span className="text-muted">Log</span>
          {one(counted(log.contacts, "contact"), "List every contact", () => onLog(""))}
          {one(`${log.today.toLocaleString("en-US")} today`, "List the contacts of today, UTC", () => onLog("date:today"))}
          {one(`${log.confirmed.toLocaleString("en-US")} confirmed`, "List the contacts confirmed by card, LoTW or eQSL", () => onLog("confirmed:yes"))}
          {one(counted(log.entities, "entity", "entities"), "List the entities worked, under Awards", onEntities)}
        </>
      )}
      {spots.length > 0 && (
        <>
          <span className="ml-2 text-muted">Heard</span>
          {one(counted(heardCalls(spots), "station"), "List every spot, without filters", onHeard)}
          {entities > 0 && one(counted(entities, "entity", "entities"), "List the entities heard", onHeardEntities)}
        </>
      )}
      {log?.last && (
        <>
          <span className="ml-2 text-muted">Last</span>
          {one(lastText(log, home, new Date().toISOString().slice(0, 10), units), "Open the last contact: time in UTC, reports sent and received, distance and bearing", () => onLast(log.last!.id))}
        </>
      )}
      {query.trim() !== "" && (
        <span className="ml-auto flex min-w-0 items-center gap-1">
          <span className="truncate text-amber">The log shows only <span className="font-mono">{query}</span></span>
          {one("Show all", "End the search. Nothing is deleted.", onAll)}
        </span>
      )}
    </div>
  )
}

/** The entities of the spots now. A press points one out in the list. */
export function HeardEntities({ spots, onEntity }: { spots: SpotRow[]; onEntity: (entity: string) => void }) {
  const all = heardEntities(spots)
  if (!all.length) return <p className="text-sm text-muted">No entity is heard now. A country file gives spots their entity.</p>
  return (
    <ul className="max-h-[60vh] overflow-auto text-sm">
      {all.map((e) => (
        <li key={e.entity} className="flex items-baseline gap-2 py-0.5">
          <Button size="sm" variant="ghost" title="Show it in the spot list" onClick={() => onEntity(e.entity)}><Flag entity={e.entity} />{e.entity}</Button>
          <span className="tabular-nums text-muted">{counted(e.calls.length, "station")}, {e.bands.join(" ")}</span>
          {e.needed && <span className="text-amber">Needed</span>}
          <span className="min-w-0 flex-1 truncate text-right font-mono text-xs text-muted">{e.calls.join(" ")}</span>
        </li>
      ))}
    </ul>
  )
}
