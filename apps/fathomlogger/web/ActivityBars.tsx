import { cn } from "@fathom/ui"

import { countText, type BandCount } from "./activitybars.ts"

/** A bar for each band with spots. A press shows only that band, and a second one all of them. */
export function ActivityBars({ counts, band, onBand }: { counts: BandCount[]; band: string; onBand: (band: string) => void }) {
  const most = Math.max(1, ...counts.map((c) => c.here + c.others))
  const high = (n: number) => ({ height: `${(36 * n) / most}px` })
  return (
    <div role="group" aria-label="Stations on each band" className="flex shrink-0 items-end gap-1 overflow-x-auto border-b border-line px-2 py-1 text-xs">
      {counts.map((c) => (
        <button key={c.band} type="button" aria-pressed={band === c.band} title={countText(c)} aria-label={countText(c)}
          className={cn("flex min-w-10 flex-col items-center rounded px-1 hover:bg-wash", band === c.band && "bg-wash font-semibold")} onClick={() => onBand(band === c.band ? "" : c.band)}>
          <span className="tabular-nums">{c.here + c.others}</span>
          <span aria-hidden className="w-5 bg-line" style={high(c.others)} />
          <span aria-hidden className="w-5 bg-foam" style={high(c.here)} />
          <span className="text-muted">{c.band}</span>
        </button>
      ))}
      {!counts.length ? <span className="text-muted">No spots to count</span> : (
        <span className="ml-2 flex shrink-0 flex-col self-center text-muted">
          <span><span aria-hidden className="mr-1 inline-block size-2.5 bg-foam" />heard here</span>
          <span><span aria-hidden className="mr-1 inline-block size-2.5 bg-line" />other feeds</span>
        </span>
      )}
    </div>
  )
}
