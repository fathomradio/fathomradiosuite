import { across, horizonView } from "./horizon.ts"
import { compass, type Pass, type Position } from "./passes.ts"

const TALL = 90

/** The pass as it moves over the horizon, for an operator looking that way. */
export function HorizonChart({ pass, now }: { pass: Pass; now: Position | null }) {
  const view = horizonView(pass.sky)
  const scale = 200 / view.width
  const y = (elevation: number) => TALL - Math.max(0, elevation)
  const x = now && now.elevation >= 0 ? across(view, now.azimuth) : undefined
  const marks = Array.from({ length: 8 }, (_, i) => i * 45).flatMap(az => {
    const at = across(view, az)
    return at === undefined ? [] : [{ az, at: at * scale }]
  })
  return (
    <figure className="flex flex-col gap-1">
      <svg viewBox="-16 -6 222 112" className="w-full" role="img"
        aria-label={`${pass.name} over the horizon, from ${compass(pass.startAzimuth)} to ${compass(pass.endAzimuth)}, ${Math.round(pass.peakElevation)} degrees high`}>
        {[0, 30, 60, 90].map(e => (
          <g key={e}>
            <path d={`M0 ${y(e)}H200`} stroke="var(--color-line)" strokeWidth={e === 0 ? 1.6 : 0.8} />
            <text x={-3} y={y(e)} fontSize={8} textAnchor="end" dominantBaseline="central" fill="var(--color-muted)">{e}°</text>
          </g>
        ))}
        {marks.map(({ az, at }) => (
          <g key={az}>
            <path d={`M${at.toFixed(1)} ${TALL}v3`} stroke="var(--color-muted)" strokeWidth={0.8} />
            <text x={at} y={TALL + 9} fontSize={8} textAnchor="middle" fill="var(--color-muted)">{compass(az)}</text>
          </g>
        ))}
        {view.lines.map((line, i) => (
          <polyline key={i} points={line.map(([at, el]) => `${(at * scale).toFixed(1)},${y(el).toFixed(1)}`).join(" ")} fill="none" stroke="var(--color-amber)" strokeWidth={2} />
        ))}
        {x !== undefined && <circle cx={x * scale} cy={y(now!.elevation)} r={4} fill="var(--color-foam)" />}
      </svg>
      <figcaption className="text-xs text-muted">Over the horizon, for flat ground without trees or buildings</figcaption>
    </figure>
  )
}
