import { cn } from "@fathom/ui"
import type { MouseEvent } from "react"

import { spotKey, type SpotRow } from "./bus.ts"
import type { SortBy } from "./columns.ts"
import { Flag } from "./Flag.tsx"
import type { RosterRow } from "./rules.ts"
import type { TileEntity } from "./spotview.ts"

/** The spots as small boxes, many to a row. Keys and clicks work as in the list. */
export function SpotTiles({ spots, entity, markOf, tuned, flash, heard, selected, onSelect, onQsy, onMenu }: {
  spots: RosterRow[]
  entity: TileEntity
  markOf: (spot: RosterRow) => string | null
  tuned: (spot: RosterRow) => boolean
  flash: string
  heard: boolean
  selected: number
  onSelect: (i: number) => void
  onQsy: (spot: SpotRow) => void
  onMenu: (e: MouseEvent, i: number, cell: SortBy) => void
}) {
  if (!spots.length) return <p className="px-3 py-6 text-sm text-muted">{heard ? "No spot matches the filters and rules." : "No spots yet."}</p>
  return (
    <div role="listbox" aria-label="Spot tiles" className="flex min-h-0 flex-1 flex-wrap content-start gap-1 overflow-auto p-1">
      {spots.map((s, i) => (
        <div
          key={spotKey(s)}
          role="option"
          aria-selected={i === selected}
          title={[`${s.mhz} MHz ${s.mode}`, s.heardMe && "Heard you", s.entity, ...s.watched, ...s.needs, s.comment].filter(Boolean).join(" · ")}
          onClick={() => onSelect(i)}
          onDoubleClick={() => onQsy(s)}
          onContextMenu={(e) => onMenu(e, i, "call")}
          className={cn(
            "w-32 cursor-default overflow-hidden rounded border border-l-4 border-line px-1.5 py-0.5 text-xs",
            markOf(s) && "border-l-amber", i === selected && "bg-wash outline outline-1 outline-ink", s.dupe && "text-muted",
            flash !== "" && s.entity === flash && "ring-2 ring-amber motion-safe:animate-pulse",
          )}
        >
          <div className="flex items-baseline justify-between gap-1">
            <span className={cn("truncate font-mono text-sm font-medium", s.dupe && "line-through")}>{s.call}</span>
            {tuned(s) && <span className="text-amber">Tuned</span>}
          </div>
          <div className="truncate font-mono text-muted">{s.mhz} {s.mode}</div>
          {entity !== "" && s.entity && (
            <div className="truncate text-muted">
              {entity === "prefix" ? <span className="font-mono">{s.prefix ?? s.entity}</span> : <><Flag entity={s.entity} />{entity === "name" ? s.entity : <span className="sr-only">{s.entity}</span>}</>}
            </div>
          )}
          {(s.activations.length > 0 || s.watched.length + s.needs.length > 0) && (
            <div className="truncate text-amber">{[...s.activations.map((a) => a.reference ?? a.program), ...s.watched, ...s.needs].join(", ")}</div>
          )}
        </div>
      ))}
    </div>
  )
}
