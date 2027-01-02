import { Button, cn } from "@fathom/ui"
import { useEffect, useRef, useState, type MouseEvent } from "react"

import { BANDS, LABEL_PX, mapHeight, placeHz, placeLabels, ticks } from "./bandmap.ts"
import { spotKey, type SpotRow } from "./bus.ts"
import type { SortBy } from "./columns.ts"
import type { RosterRow } from "./rules.ts"
import { formatFrequency } from "./entry.ts"

const SCALE_PX = 84
const LEAD_PX = 28
const ZOOMS = [1, 2, 4, 8]

/**
 * One band as a scale, low at the top. A click selects and a double click
 * QSYs, as in the list. Clicking the scale does nothing, so it cannot move the radio.
 */
export function BandMap({
  spots,
  markOf,
  band,
  dialHz,
  selected,
  onSelect,
  onQsy,
  tuned,
  onMenu,
}: {
  tuned: (spot: RosterRow) => boolean
  onMenu: (e: MouseEvent, i: number, cell: SortBy) => void
  /** The spots on this band, low to high. */
  spots: RosterRow[]
  /** Why a spot is highlighted, or null. */
  markOf: (spot: RosterRow) => string | null
  band: string
  /** The radio's dial, or null when there is none or its reading is old. */
  dialHz: number | null
  selected: number
  onSelect: (i: number) => void
  onQsy: (spot: SpotRow) => void
}) {
  const [zoom, setZoom] = useState(1)
  const chosen = useRef<HTMLDivElement>(null)
  const height = mapHeight(zoom, spots.length)
  const places = spots.map((s) => placeHz(s.freqHz, band, height))
  const labels = placeLabels(places, height)
  const [low, high] = BANDS[band]
  const dial = dialHz !== null && dialHz >= low && dialHz <= high ? placeHz(dialHz, band, height) : null
  const key = spots[selected] ? spotKey(spots[selected]) : null
  // Braces matter: some browsers return a promise here, and an effect may not.
  useEffect(() => {
    chosen.current?.scrollIntoView({ block: "nearest" })
  }, [key, zoom])

  return (
    <section aria-label="Band map" className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-2 border-b border-line px-3 py-1 text-xs text-muted">
        <h2 className="font-medium">{band}</h2>
        <span className="flex-1">{spots.length === 0 ? "No spots on this band" : `${spots.length} ${spots.length === 1 ? "spot" : "spots"}`}</span>
        <Button variant="ghost" size="sm" aria-label="Zoom out" disabled={zoom === ZOOMS[0]} onClick={() => setZoom(zoom / 2)}>−</Button>
        <span aria-live="polite">{zoom}×</span>
        <Button variant="ghost" size="sm" aria-label="Zoom in" disabled={zoom === ZOOMS.at(-1)} onClick={() => setZoom(zoom * 2)}>+</Button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        <div className="relative" style={{ height }}>
          <svg aria-hidden className="absolute left-0 top-0 text-muted" width={SCALE_PX + LEAD_PX} height={height}>
            <line x1={SCALE_PX} x2={SCALE_PX} y1={LABEL_PX / 2} y2={height - LABEL_PX / 2} stroke="currentColor" />
            {ticks(band, height).map((hz) => {
              const y = placeHz(hz, band, height)
              return (
                <g key={hz}>
                  <line x1={SCALE_PX - 6} x2={SCALE_PX} y1={y} y2={y} stroke="currentColor" />
                  <text x={SCALE_PX - 10} y={y} textAnchor="end" dominantBaseline="central" fill="currentColor" className="font-mono text-xs">
                    {formatFrequency(hz)}
                  </text>
                </g>
              )
            })}
            {spots.map((s, i) => (
              <line key={spotKey(s)} x1={SCALE_PX} x2={SCALE_PX + LEAD_PX} y1={places[i]} y2={labels[i]} stroke="currentColor" opacity={i === selected ? 1 : 0.5} />
            ))}
          </svg>
          {dial !== null && (
            <div role="img" aria-label={`Radio at ${formatFrequency(dialHz)} MHz`} className="pointer-events-none absolute left-0 border-t-2 border-amber" style={{ top: dial - 1, width: SCALE_PX }} />
          )}
          <div role="listbox" aria-label="Spots by frequency">
            {spots.map((s, i) => (
              <div
                key={spotKey(s)}
                ref={i === selected ? chosen : undefined}
                role="option"
                aria-selected={i === selected}
                title={`${s.mhz} MHz · heard by ${s.reporter}${s.comment ? ` · ${s.comment}` : ""}`}
                onClick={() => onSelect(i)}
                onDoubleClick={() => onQsy(s)}
                onContextMenu={(e) => onMenu(e, i, "call")}
                className={cn("absolute right-0 flex cursor-default items-center gap-2 overflow-hidden whitespace-nowrap border-l-4 px-1 text-sm", markOf(s) ? "border-l-amber" : "border-l-transparent", i === selected && "bg-wash", s.dupe && "text-muted")}
                style={{ left: SCALE_PX + LEAD_PX, top: labels[i] - LABEL_PX / 2, height: LABEL_PX }}
              >
                <span className={cn("font-mono font-medium", s.dupe && "line-through")}>{s.call}{markOf(s) && <span className="sr-only"> highlighted</span>}</span>
                <span className="font-mono text-xs text-muted">{s.mhz} {s.mode}</span>
                {tuned(s) && <span className="text-xs text-amber">Tuned</span>}
                {s.dupe && <span className="text-xs">worked</span>}
                {s.activations.map((a) => <span key={`${a.program}${a.reference}`} className="font-mono text-xs">{a.reference ?? a.program}</span>)}
                {s.watched.map((name) => <span key={name} title="Matches a watch" className="rounded border border-amber px-1 text-xs">{name}</span>)}
                {s.needs.map((n) => <span key={n} className="rounded border border-line px-1 text-xs text-amber">{n}</span>)}
              </div>
            ))}
          </div>
        </div>
      </div>
    </section>
  )
}
