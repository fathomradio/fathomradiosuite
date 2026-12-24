import { cn } from "@fathom/ui"
import { useEffect, useMemo, useState } from "react"

import { countText, withAround, type BandCount } from "./activitybars.ts"
import type { Around, Backend } from "./api.ts"
import { utcClock } from "./entry.ts"

/** PSK Reporter wants five minutes between questions. */
const EVERY_MS = 5 * 60_000

type Props = {
  counts: BandCount[]
  band: string
  onBand: (band: string) => void
  /** Show what is heard around `grid`, the profile's. */
  around: boolean
  onAround: (on: boolean) => void
  grid: string
  /** The mode that counts. */
  fits: (mode: string) => boolean
  offline: boolean
  backend: Pick<Backend, "heardAround">
}

/** A bar for each band with spots. A press shows only that band, and a second one all of them. */
export function ActivityBars({ counts, band, onBand, around, onAround, grid, fits, offline, backend }: Props) {
  const [heard, setHeard] = useState<Around | null>(null)
  const [problem, setProblem] = useState("")
  const square = grid.trim().slice(0, 4).toUpperCase()
  const asks = around && square.length === 4 && !offline
  useEffect(() => {
    if (!asks) return
    let live = true
    const ask = () => backend.heardAround(square).then((found) => {
      if (!live) return
      setHeard(found)
      setProblem("")
    }, (e) => live && setProblem(String(e)))
    void ask()
    const every = setInterval(ask, EVERY_MS)
    return () => { live = false; clearInterval(every) }
  }, [backend, asks, square])
  const shown = around && heard?.grid === square ? heard : null
  const bars = useMemo(() => (shown ? withAround(counts, shown.stations, fits) : counts), [counts, shown, fits])
  const most = Math.max(1, ...bars.map((c) => Math.max(c.here + c.others, c.around ?? 0)))
  const high = (n: number) => ({ height: `${(36 * n) / most}px` })
  const key = (color: string, text: string) => <span><span aria-hidden className={cn("mr-1 inline-block size-2.5", color)} />{text}</span>
  return (
    <div role="group" aria-label="Stations on each band" className="flex shrink-0 items-end gap-1 overflow-x-auto border-b border-line px-2 py-1 text-xs">
      {bars.map((c) => (
        <button key={c.band} type="button" aria-pressed={band === c.band} title={countText(c)} aria-label={countText(c)}
          className={cn("flex min-w-10 flex-col items-center rounded px-1 hover:bg-wash", band === c.band && "bg-wash font-semibold")} onClick={() => onBand(band === c.band ? "" : c.band)}>
          <span className="flex items-end gap-1">
            <span className="flex flex-col items-center">
              <span className="tabular-nums">{c.here + c.others}</span>
              <span aria-hidden className="w-5 bg-line" style={high(c.others)} />
              <span aria-hidden className="w-5 bg-foam" style={high(c.here)} />
            </span>
            {c.around !== undefined && (
              <span className="flex flex-col items-center">
                <span className="tabular-nums">{c.around}</span>
                <span aria-hidden className="w-5 bg-amber" style={high(c.around)} />
              </span>
            )}
          </span>
          <span className="text-muted">{c.band}</span>
        </button>
      ))}
      {!bars.length && <span className="self-center text-muted">No spots to count</span>}
      <span className="ml-2 flex shrink-0 flex-col self-center text-muted">
        {counts.length > 0 && key("bg-foam", "heard here")}
        {counts.length > 0 && key("bg-line", "other feeds")}
        {shown && key("bg-amber", `heard in ${square}, 15 minutes to ${utcClock(new Date(shown.atMs))} UTC`)}
        <label className="flex items-center gap-1" title="Asks PSK Reporter every five minutes while the bars are shown, and tells it only the square">
          <input type="checkbox" checked={around} onChange={(e) => onAround(e.target.checked)} />Heard around you, from PSK Reporter
        </label>
        {around && (square.length < 4 ? <span>Set a grid in the station profile first</span> : offline ? <span>Paused while the app keeps off the internet</span> : problem && <span>{problem}</span>)}
      </span>
    </div>
  )
}
