import type { LatLon } from "@fathom/map/geo"
import { Button, cn, distanceText } from "@fathom/ui"
import { useContext, useEffect, useState, type MouseEvent } from "react"

import { Flag } from "./Flag.tsx"
import { activationNote, bothActive, placeGrid } from "./activations.ts"
import { spotKey, type SpotRow } from "./bus.ts"
import { countiesOf, COLUMNS, columnsFor, INKS, moved, reach, sorted, USUAL, type Column, type Ink, type Layout, type SortBy, services, stateOf } from "./columns.ts"
import { memberText } from "./lists.ts"
import { ageText, dtText, turnOf } from "./decodes.ts"
import { utcClock } from "./entry.ts"
import { reachText } from "./reach.ts"
import { callsCq, isContest, type RosterRow } from "./rules.ts"
import { UnitsContext } from "./units.ts"

const TITLE = Object.fromEntries(COLUMNS) as Record<Column, string>
const INK: Record<Ink, string> = { "": "", muted: "text-muted", accent: "text-amber", bold: "font-bold" }
const MONO: Column[] = ["mhz", "band", "mode", "grid", "km", "bearing", "zone", "itu", "prefix", "heard", "db", "dt", "audio", "to"]

function Cell({ column, spot: s, myRef, home }: { column: Column; spot: RosterRow; myRef: string; home: LatLon | null }) {
  const units = useContext(UnitsContext)
  switch (column) {
    case "mhz": return (
      <>
        {s.mhz}
        {s.movedTo ? <div className="whitespace-nowrap font-sans text-xs text-amber" title="Later reports have it there">now {s.movedTo}</div>
          : s.movedFrom && <div className="whitespace-nowrap font-sans text-xs text-muted" title="It was there before">was {s.movedFrom}</div>}
      </>
    )
    case "band": return s.band
    case "mode": return <>{s.mode}{(callsCq(s.comment) || isContest(s.comment)) && <div className="text-xs text-muted">{isContest(s.comment) ? "Contest" : "CQ"}</div>}</>
    case "needed":
      return (
        <span className="text-xs">
          {s.exchange && <span className="mr-1 whitespace-nowrap rounded border border-accent px-1 font-medium">{s.exchange}</span>}
          {!s.heardMe && s.reach && <span title={reachText(s)} className="mr-1 rounded border border-line px-1 text-xs text-muted">heard you there</span>}
          {s.heardMe && <span title="Reported your call on this band in the last hour" className="mr-1 rounded border border-line px-1 text-xs text-muted">heard you</span>}
          {s.watched.map((name) => (
            <span key={name} title="Matches a watch" className="mr-1 whitespace-nowrap rounded border border-amber px-1">{name}</span>
          ))}
          {s.needs.map((n) => (
            <span key={n} className="mr-1 whitespace-nowrap rounded border border-line px-1">{n}</span>
          ))}
        </span>
      )
    case "refs":
      return (
        <div className="text-xs">
          {s.activations.map((a) => (
            <div key={`${a.program}${a.reference}`}>
              <span className="whitespace-nowrap font-mono">{a.reference ?? a.program}</span>
              {a.name && ` ${a.name}`}
              {activationNote(a) && <span className="text-muted"> · {activationNote(a)}</span>}
            </div>
          ))}
          {s.announced && <div className="text-muted" title="It announced this visit. It has not said it is there.">planned <span className="font-mono">{s.announced.join(", ")}</span></div>}
          {bothActive(s.activations, myRef) && <span className="whitespace-nowrap rounded border border-line px-1">{bothActive(s.activations, myRef)}</span>}
        </div>
      )
    case "entity": return s.entity && <><Flag entity={s.entity} />{s.entity}</>
    case "continent": return s.continent
    case "zone": return s.cqZone
    case "itu": return s.ituZone
    case "prefix": return s.prefix
    case "state": {
      const of = stateOf(s)
      return of && (of.home ? <span className="text-muted" title="The spot gave no state. This is the station's home address.">{of.state} <span className="text-xs">home</span></span> : of.state)
    }
    case "county": {
      const all = countiesOf(s)
      if (!all.length) return null
      const why = all.length > 1 ? "The home address could be in any of these. Look the call up to settle it." : "By the station's home address"
      return <span className="text-muted" title={why}>{all.join(" or ")} <span className="text-xs">{all.length > 1 ? "?" : "home"}</span></span>
    }
    case "grid": return s.grid ?? (placeGrid(s) && <span className="text-muted" title="The station gave no grid. This is where its park or summit is.">{placeGrid(s)} <span className="text-xs">by {s.activations.find((a) => a.grid)!.reference}</span></span>)
    case "services": return services(s) && <span className="text-xs" title={memberText(s.member)}>{services(s)}</span>
    case "km": {
      const way = reach(s, home)
      return way && <span className="whitespace-nowrap">{distanceText(way.km, units)}</span>
    }
    case "bearing": {
      const way = reach(s, home)?.bearing
      return way === undefined || way === null ? null : `${way}°`
    }
    case "spotter":
      return (
        <div className="text-xs" title={[s.reporterContinent, s.reporterZone && `CQ zone ${s.reporterZone}`].filter(Boolean).join(", ") || undefined}>
          <span className="font-mono">{s.reporter}</span>
          {s.sources.length > 1 && s.ages
            ? s.sources.map((source) => <div key={source} className="whitespace-nowrap text-muted">{source} {s.ages![source] !== undefined && <Age at={s.ages![source]} />}</div>)
            : <div className="text-muted">{s.sources.join(" ")}</div>}
        </div>
      )
    case "heard": return utcClock(new Date(s.heardMs))
    case "comment": return s.comment
    case "db": return s.decode && <span title={s.decode.doubtful ? "The decoder was not sure of the text" : undefined}>{s.decode.snr}{s.decode.doubtful && " ?"}</span>
    case "dt": return s.decode && dtText(s.decode.dtMs)
    case "audio": return s.decode?.audioHz
    case "to": return s.decode?.to
    case "turn": return s.decode && turnOf(s.decode, s.periodS)
    case "age": return <Age at={s.heardMs} />
    case "gave": return s.gave && <span title="The last report it sent you"><span className="font-mono">{s.gave.db}</span> <span className="text-xs text-muted"><Age at={s.gave.atMs} /> ago</span></span>
    case "program": return s.decode?.program
    case "rank": return s.judged && s.judged.rank > 0 && <span className="tabular-nums" title={s.judged.reasons.join("; ")}>{s.judged.rank}</span>
    case "chance": return s.judged && s.judged.chance !== "unknown" && <span className="text-xs" title={s.judged.reasons.join("; ")}>{s.judged.chance}</span>
    case "callers": return s.judged && (s.judged.callers !== null ? <span className="tabular-nums" title="Stations read calling it in the last 2 minutes">{s.judged.callers}</span> : s.judged.busy && <span className="text-xs text-muted" title="By its comment or its many spotters">may be busy</span>)
    case "trust": return s.trust && <span className="whitespace-nowrap text-xs" title={`Reported by ${s.reporters} ${s.reporters === 1 ? "station" : "stations"}`}>{s.trust} <span className="text-muted">{s.reporters}</span></span>
  }
}

/** How long ago, kept up to date each second. */
function Age({ at }: { at: number }) {
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    const every = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(every)
  }, [])
  return <span className="whitespace-nowrap">{ageText(at, now)}</span>
}

/** Spots beside the log. Alt+Up/Down select; Ctrl+Enter or a double click QSYs. */
export function SpotPane({ spots, layout, home, markOf, heard, myRef, selected, tuned, flash, onLayout, onSelect, onQsy, onMenu }: {
  /** Whether the radio is on it. */
  tuned: (spot: RosterRow) => boolean
  /** The entity being pointed out, or empty. */
  flash: string
  onMenu: (e: MouseEvent, i: number, cell: SortBy) => void
  /** In the order to show. */
  spots: RosterRow[]
  layout: Layout
  /** The middle of the operator's grid, for range and bearing. */
  home: LatLon | null
  /** Why a spot is highlighted, or null. */
  markOf: (spot: RosterRow) => string | null
  /** Whether there are any before the filters. */
  heard: boolean
  /** This station's own park or summit. */
  myRef: string
  selected: number
  onLayout: (next: Layout) => void
  onSelect: (i: number) => void
  onQsy: (spot: SpotRow) => void
}) {
  const columns = columnsFor(layout, spots)
  const heading = (by: SortBy, title: string) => {
    const now = layout.sort?.by === by ? (layout.sort.down ? "descending" : "ascending") : "none"
    return (
      <th key={by} scope="col" aria-sort={now} className={cn("whitespace-nowrap bg-panel px-2 py-1 font-medium", by === "call" && "sticky left-0 z-10")}>
        <button type="button" title="Sort" className="font-medium" onClick={() => onLayout(sorted(layout, by))}>
          {title}<span aria-hidden>{now === "ascending" ? " ▲" : now === "descending" ? " ▼" : ""}</span>
        </button>
      </th>
    )
  }
  return (
    <section aria-label="Spots" className="flex min-h-0 flex-1 flex-col">
      <h2 className="border-b border-line px-2 py-1 text-xs font-medium text-muted">Spots</h2>
      {spots.length === 0 ? (
        <p className="px-3 py-6 text-sm text-muted">{heard ? "No spot matches the filters and rules." : "No spots yet."}</p>
      ) : (
        <div className="isolate min-h-0 flex-1 overflow-auto">
          <table role="grid" aria-label="Spot list" className="w-full border-separate border-spacing-0 text-sm">
            <thead className="sticky top-0 z-20 text-left text-xs text-muted">
              <tr>
                {heading("call", "Call")}
                {columns.map((c) => heading(c, TITLE[c]))}
              </tr>
            </thead>
            <tbody>
              {spots.map((s, i) => (
                <tr
                  key={spotKey(s)}
                  aria-selected={i === selected}
                  onClick={() => onSelect(i)}
                  onDoubleClick={() => onQsy(s)}
                  onContextMenu={(e) => onMenu(e, i, ((e.target as Element).closest<HTMLElement>("[data-cell]")?.dataset.cell ?? "call") as SortBy)}
                  className={cn(i === selected && "bg-wash", s.dupe && "text-muted", flash !== "" && s.entity === flash && "text-amber motion-safe:animate-pulse")}
                >
                  {/* Opaque, because the other columns scroll under it. */}
                  <td className={cn(
                    "sticky left-0 border-l-4 border-t border-t-line px-2 py-1 font-mono font-medium",
                    i === selected ? "bg-panel" : "bg-abyss",
                    markOf(s) ? "border-l-amber" : "border-l-transparent",
                    s.dupe && "line-through",
                  )}>
                    {s.call}
                    {tuned(s) && <span className="ml-1 font-sans text-xs text-amber">Tuned</span>}
                    {markOf(s) && <span className="sr-only"> highlighted</span>}
                    {s.maybe && <div className="whitespace-nowrap font-sans text-xs font-normal text-amber" title={`More stations report ${s.maybe} on this frequency`}>maybe {s.maybe}</div>}
                    {s.entity && !columns.includes("entity") && <div data-cell="entity" className="font-sans text-xs font-normal text-muted"><Flag entity={s.entity} />{s.entity}</div>}
                  </td>
                  {columns.map((c) => (
                    <td key={c} data-cell={c} className={cn("border-t border-line px-2 py-1", MONO.includes(c) && "font-mono", c === "refs" && "min-w-44", INK[layout.inks[c] ?? ""])}>
                      <Cell column={c} spot={s} myRef={myRef} home={home} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  )
}

/** Choose the columns, their order and how each one looks. */
export function ColumnsPanel({ layout, field, onChange }: { layout: Layout; field: string; onChange: (next: Layout) => void }) {
  return (
    <div className="flex max-h-[70vh] flex-col gap-3 overflow-auto text-sm">
      <p className="text-xs text-muted">The call comes first and stays in view. Choose a heading in the list to sort by it, again to turn it around, and once more for the newest first.</p>
      <ul aria-label="Columns">
        {layout.order.map((c, i) => (
          <li key={c} className="flex items-center gap-2 py-0.5">
            <label className="flex flex-1 items-center gap-2">
              <input type="checkbox" checked={layout.shown.includes(c)} onChange={(e) => onChange({ ...layout, shown: layout.order.filter((o) => (o === c ? e.target.checked : layout.shown.includes(o))) })} />
              {TITLE[c]}
            </label>
            <select aria-label={`Color of ${TITLE[c]}`} className={field} value={layout.inks[c] ?? ""} onChange={(e) => onChange({ ...layout, inks: { ...layout.inks, [c]: e.target.value as Ink } })}>
              {INKS.map(([ink, label]) => <option key={ink} value={ink}>{label}</option>)}
            </select>
            <Button size="sm" variant="ghost" aria-label={`Move ${TITLE[c]} earlier`} disabled={i === 0} onClick={() => onChange(moved(layout, c, -1))}>↑</Button>
            <Button size="sm" variant="ghost" aria-label={`Move ${TITLE[c]} later`} disabled={i === layout.order.length - 1} onClick={() => onChange(moved(layout, c, 1))}>↓</Button>
          </li>
        ))}
      </ul>
      <Button size="sm" variant="outline" className="self-start" onClick={() => onChange(USUAL)}>Reset</Button>
      <p className="text-xs text-muted">Mode comes into view by itself when the spots differ in it, and band does when MHz is hidden. Distance and Bearing need your grid in the profile and a grid in the spot. Entity, continent and zone need a country file.</p>
    </div>
  )
}
