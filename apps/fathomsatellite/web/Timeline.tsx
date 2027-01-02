import { clock, compass, passKey, span, type Pass } from "./passes.ts"
import { hourMarks, timeline } from "./timeline.ts"

const DAY_S = 86400

/**
 * The next 24 hours of passes as bars, taller for a higher peak. The list
 * beside it says the same to the keyboard and to a screen reader.
 */
export function Timeline({ passes, selected, now, hours, local, isShared, onSelect }: {
  passes: readonly Pass[]
  selected: Pass | undefined
  now: number
  /** How far ahead the search went. */
  hours: number
  local: boolean
  isShared: (pass: Pass) => boolean
  onSelect: (pass: Pass) => void
}) {
  const end = now + Math.min(DAY_S, hours * 3600)
  const bars = timeline(passes, now, end)
  const lanes = Math.max(1, ...bars.map(b => b.lane + 1))
  const at = (utc: number) => `${((utc - now) / (end - now)) * 100}%`
  return (
    <div aria-hidden="true" className="mb-3 max-h-48 overflow-y-auto rounded-md border border-line px-3">
      <div className="relative" style={{ height: `${lanes * 1.75 + 1.25}rem` }}>
        {hourMarks(now, end, hours > 8 ? 3 : 1, local).map(m => (
          <div key={m.utc} className="absolute inset-y-0 border-l border-line pl-1 text-xs text-muted" style={{ left: at(m.utc) }}>
            {String(m.hour).padStart(2, "0")}
          </div>
        ))}
        {bars.map(({ pass, lane, left, width, height }) => (
          <div key={passKey(pass)} onClick={() => onSelect(pass)}
            title={`${pass.name}, ${clock(pass.start, local)}, ${compass(pass.startAzimuth)} ${Math.round(pass.startAzimuth)}° to ${compass(pass.endAzimuth)} ${Math.round(pass.endAzimuth)}°, peak ${Math.round(pass.peakElevation)}°, ${span(pass.end - pass.start)}${isShared(pass) ? ", shared" : ""}${pass.byEye.length > 0 ? ", may be seen by eye" : ""}`}
            className="absolute flex cursor-pointer items-end"
            style={{ left: `${left * 100}%`, width: `max(${width * 100}%, 5px)`, top: `${lane * 1.75 + 1.25}rem`, height: "1.5rem" }}>
            {pass.byEye.length > 0 && <div className="absolute -top-1 left-1/2 size-1.5 -translate-x-1/2 rounded-full bg-foam" />}
            {isShared(pass) && <div className="absolute -bottom-1 h-0.5 w-full bg-foam" />}
            <div className={`w-full rounded-t-sm ${pass === selected ? "bg-amber" : pass.start <= now ? "bg-foam" : "bg-muted"}`}
              style={{ height: `${Math.max(12, height * 100)}%` }} />
          </div>
        ))}
      </div>
      {(bars.some(b => b.pass.byEye.length > 0) || bars.some(b => isShared(b.pass))) && (
        <p className="pb-1 text-xs text-muted">Dot above: may be visible to the eye. Line below: shared with a partner.</p>
      )}
    </div>
  )
}

/** How high the satellite stands through the pass. */
export function ElevationChart({ pass, now, local, shared }: { pass: Pass; now: number; local: boolean; shared: readonly { call: string; start: number; end: number }[] }) {
  const x = (utc: number) => ((utc - pass.start) / (pass.end - pass.start)) * 200
  const y = (elevation: number) => 90 - Math.max(0, elevation)
  return (
    <figure className="flex flex-col gap-1">
      <svg viewBox="-16 -6 222 102" className="w-full" role="img"
        aria-label={`Elevation of ${pass.name}: peaks at ${Math.round(pass.peakElevation)} degrees, ${span(pass.peak - pass.start)} after it rises`}>
        {shared.map(w => <rect key={`${w.call} ${w.start}`} x={x(w.start)} y={0} width={x(w.end) - x(w.start)} height={90} fill="var(--color-foam)" opacity={0.15} />)}
        {[0, 30, 60, 90].map(e => (
          <g key={e}>
            <path d={`M0 ${y(e)}H200`} stroke="var(--color-line)" strokeWidth={0.8} />
            <text x={-3} y={y(e)} fontSize={8} textAnchor="end" dominantBaseline="central" fill="var(--color-muted)">{e}°</text>
          </g>
        ))}
        <polyline points={pass.sky.map(([t, , el]) => `${x(t).toFixed(1)},${y(el).toFixed(1)}`).join(" ")} fill="none" stroke="var(--color-amber)" strokeWidth={2} />
        {now >= pass.start && now <= pass.end && <path d={`M${x(now).toFixed(1)} 0V90`} stroke="var(--color-foam)" strokeWidth={1.5} />}
      </svg>
      <figcaption className="text-xs text-muted">Elevation from {clock(pass.start, local).slice(11)} to {clock(pass.end, local).slice(11)}{shared.length > 0 && ". Shaded: shared with a partner"}</figcaption>
    </figure>
  )
}
