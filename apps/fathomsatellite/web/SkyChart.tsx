import { clock, skyPoint, type Pass, type Position } from "./passes.ts"

/** The pass across the sky, seen looking up with north at the top. */
export function SkyChart({ pass, now, local }: { pass: Pass; now: Position | null; local: boolean }) {
  const path = (sky: Pass["sky"]) => sky.map(([, az, el]) => skyPoint(az, el).map(v => v.toFixed(4)).join(",")).join(" ")
  // What is behind it is dotted. Before the pass that is nothing.
  const at = now?.utc ?? pass.start
  const [px, py] = skyPoint(pass.peakAzimuth, pass.peakElevation)
  const [sx, sy] = skyPoint(pass.startAzimuth, pass.sky[0]![2])
  const here = now && now.elevation >= 0 ? skyPoint(now.azimuth, now.elevation) : null
  const minutes = pass.sky.filter(([t], i) => i > 0 && Math.floor(t / 60) !== Math.floor(pass.sky[i - 1]![0] / 60))
  return (
    <figure className="flex flex-col gap-1">
      <svg viewBox="-1.18 -1.18 2.36 2.36" role="img" className="w-full max-w-64 self-center"
        aria-label={`Sky path of ${pass.name}: rises at azimuth ${Math.round(pass.startAzimuth)}, peaks at azimuth ${Math.round(pass.peakAzimuth)} and elevation ${Math.round(pass.peakElevation)}, sets at azimuth ${Math.round(pass.endAzimuth)}`}>
        {[1, 2 / 3, 1 / 3].map(r => <circle key={r} r={r} fill="none" stroke="var(--color-line)" strokeWidth={0.01} />)}
        <path d="M-1 0H1M0 -1V1" stroke="var(--color-line)" strokeWidth={0.01} />
        {([["N", 0, -1.09], ["E", 1.09, 0], ["S", 0, 1.09], ["W", -1.09, 0]] as const).map(([t, x, y]) => (
          <text key={t} x={x} y={y} fontSize={0.12} textAnchor="middle" dominantBaseline="central" fill="var(--color-muted)">{t}</text>
        ))}
        <text x={0.03} y={-1 / 3 + 0.08} fontSize={0.08} fill="var(--color-muted)">60°</text>
        <text x={0.03} y={-2 / 3 + 0.08} fontSize={0.08} fill="var(--color-muted)">30°</text>
        <polyline points={path(pass.sky.filter(([t]) => t >= at))} fill="none" stroke="var(--color-amber)" strokeWidth={0.025} />
        <polyline points={path(pass.sky.filter(([t]) => t <= at))} fill="none" stroke="var(--color-amber)" strokeWidth={0.025} strokeDasharray="0.02 0.03" opacity={0.6} />
        {pass.byEye.map(([from, to]) => (
          <polyline key={from} points={path(pass.sky.filter(([t]) => t >= from && t <= to))} fill="none" stroke="var(--color-foam)" strokeWidth={0.07} opacity={0.5} />
        ))}
        {minutes.map(([t, az, el]) => {
          const [x, y] = skyPoint(az, el)
          return <circle key={t} cx={x} cy={y} r={0.018} fill="var(--color-amber)" />
        })}
        <circle cx={sx} cy={sy} r={0.045} fill="var(--color-abyss)" stroke="var(--color-amber)" strokeWidth={0.02} />
        <circle cx={px} cy={py} r={0.045} fill="var(--color-amber)" />
        {here && <circle cx={here[0]} cy={here[1]} r={0.06} fill="var(--color-foam)" />}
      </svg>
      <figcaption className="text-xs text-muted">
        Open circle: rise. Filled circle: peak at {clock(pass.peak, local)}. One dot per minute.{pass.byEye.length > 0 && " Thick line: may be visible to the eye."}
      </figcaption>
    </figure>
  )
}
