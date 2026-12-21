import { useMemo } from "react"

import { toLocator, type LatLon } from "./geo.ts"
import {
  DEFAULT_GREYLINE_BAND,
  describeCrossing,
  describeWindow,
  greylineWindows,
  sunTimes,
  type GreylineBand,
  type SunLevel,
} from "./sun.ts"

export interface SunCardProps {
  /** The point or cell being inspected. */
  position: LatLon
  /** UTC date for the sun times, and the start of the greyline search. */
  utc: Date
  /** When given, greyline windows between home and `position` are listed. */
  home?: LatLon
  /** Days of greyline windows to list. Default 1. */
  days?: number
  band?: GreylineBand
  /** Heading, for example a callsign or locator. Defaults to the locator. */
  label?: string
  className?: string
}

const LEVELS: { level: SunLevel; name: string }[] = [
  { level: "sunrise", name: "Sunrise – sunset" },
  { level: "civil", name: "Civil twilight" },
  { level: "nautical", name: "Nautical twilight" },
  { level: "astronomical", name: "Astronomical twilight" },
]

/**
 * Sun times and greyline windows for an inspected point, as text. Computed
 * offline; the card fetches nothing. Twilight rows give the start of morning
 * twilight and the end of evening twilight.
 */
export function SunCard({
  position,
  utc,
  home,
  days = 1,
  band = DEFAULT_GREYLINE_BAND,
  label,
  className,
}: SunCardProps) {
  const utcMs = utc.getTime()
  const times = useMemo(() => sunTimes(position, new Date(utcMs)), [position, utcMs])
  const windows = useMemo(
    () => (home ? greylineWindows(home, position, new Date(utcMs), { days, band }) : []),
    [home, position, utcMs, days, band],
  )
  const day = new Date(utcMs)
  return (
    <section className={className} aria-label={`Sun times for ${label ?? toLocator(position, 3)}`}>
      <h3 className="text-sm font-medium">{label ?? toLocator(position, 3)}</h3>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 text-xs tabular-nums">
        <dt className="text-muted">Solar noon</dt>
        <dd>
          {describeNoon(times.noon, times.noonElevation, day)}
        </dd>
        {LEVELS.map(({ level, name }) => (
          <div key={level} className="contents">
            <dt className="text-muted">{name}</dt>
            <dd>{describeCrossing(times[level], level, day)}</dd>
          </div>
        ))}
      </dl>
      {home ? (
        <>
          <h4 className="mt-2 text-xs font-medium">
            Greyline with home, next {days === 1 ? "24 hours" : `${days} days`}
          </h4>
          {windows.length ? (
            <ul className="text-xs tabular-nums">
              {windows.map((w) => (
                <li key={w.start.getTime()}>{describeWindow(w, day)}</li>
              ))}
            </ul>
          ) : (
            <p className="text-xs text-muted">No greyline window in this period.</p>
          )}
        </>
      ) : null}
    </section>
  )
}

function describeNoon(noon: Date, elevation: number, day: Date): string {
  const at = noon.toISOString().slice(0, 10) === day.toISOString().slice(0, 10)
    ? noon.toISOString().slice(11, 16)
    : `${noon.toISOString().slice(0, 10)} ${noon.toISOString().slice(11, 16)}`
  return `${at} UTC, elevation ${elevation.toFixed(1)}°`
}
