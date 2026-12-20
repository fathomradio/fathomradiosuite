import { useMemo, useState, type PointerEvent } from "react"

import { BASE_ATTRIBUTION, coastlines } from "./coastline.ts"
import { greatCirclePath, toLocator, type LatLon } from "./geo.ts"
import {
  boxOutline,
  fromHome,
  graticule,
  maidenheadLines,
  majorParallels,
  nightShade,
  project,
  projectLine,
  rangeRings,
  toPathData,
  unproject,
  type Point,
  type Projection,
} from "./projection.ts"
import { describeRow, formatBearing, formatDistance, type StationRow } from "./stations.ts"

/** Projected units are scaled to this many SVG units. */
const S = 500

export interface MapViewProps {
  projection: Projection
  rows: readonly StationRow[]
  home?: LatLon
  /** UTC instant for night shading. Omit to draw no shading. */
  utc?: Date
  /** Draw the bundled coastlines. */
  coastline?: boolean
  /** Draw Maidenhead field lines. */
  maidenhead?: boolean
  /** Graticule spacing in degrees; 0 hides it. */
  graticuleDeg?: number
  majorParallels?: boolean
  rangeRingsKm?: readonly number[]
  /** Shared with the station list. A selected row gets a path from home. */
  selectedKey?: string
  /** Selection only highlights. Tuning, pointing and logging are separate actions. */
  onSelect?: (row: StationRow) => void
  distanceUnit?: "km" | "mi"
  label?: string
  className?: string
}

interface Cursor {
  position: LatLon
  distanceKm?: number
  bearing?: number
}

/**
 * Offline SVG map: bundled coastlines, graticule, Maidenhead fields, twilight shading, range
 * rings, station pins and locator cells, and the great-circle path to the
 * selected station. It fetches nothing. Pair it with
 * `StationList`, which is the keyboard-accessible view of the same rows.
 */
export function MapView({
  projection,
  rows,
  home,
  utc,
  coastline = true,
  maidenhead = true,
  graticuleDeg = 30,
  majorParallels: showParallels = false,
  rangeRingsKm = [],
  selectedKey,
  onSelect,
  distanceUnit = "km",
  label = "Station map",
  className,
}: MapViewProps) {
  const [cursor, setCursor] = useState<Cursor>()
  const line = (points: readonly LatLon[]) => toPathData(projectLine(projection, points), S)
  const utcMs = utc?.getTime()

  const base = useMemo(() => {
    const ln = (points: readonly LatLon[]) => toPathData(projectLine(projection, points), S)
    return {
      coast: coastline ? coastlines().map(ln).join("") : "",
      graticule: graticuleDeg > 0 ? graticule(graticuleDeg).map(ln).join("") : "",
      fields: maidenhead ? maidenheadLines(1).map(ln).join("") : "",
      parallels: showParallels ? majorParallels().map((p) => ln(p.line)).join("") : "",
    }
  }, [projection, coastline, graticuleDeg, maidenhead, showParallels])

  const shade = useMemo(() => {
    if (utcMs === undefined) return []
    return nightShade(new Date(utcMs)).map((run) => ({
      level: run.level,
      d: toPathData(projectLine(projection, boxOutline(run, 3), 0.3), S) + "Z",
    }))
  }, [projection, utcMs])

  const rings = home && rangeRingsKm.length ? rangeRings(home, rangeRingsKm).map(line).join("") : ""
  const selected = rows.find((r) => r.key === selectedKey)
  const selectedPath =
    home && selected && selected.location.kind !== "unknown"
      ? greatCirclePath(home, selected.location.position)
      : undefined
  const homePoint = home ? project(projection, home) : undefined
  const round = projection.kind === "azimuthal"

  function onPointerMove(event: PointerEvent<SVGSVGElement>) {
    const svg = event.currentTarget
    const box = svg.getBoundingClientRect()
    const q: Point = {
      x: ((event.clientX - box.left) / box.width) * 2 - 1,
      y: ((event.clientY - box.top) / box.height) * 2 - 1,
    }
    const position = unproject(projection, q)
    if (!position) return setCursor(undefined)
    setCursor(home ? { position, ...fromHome(home, position) } : { position })
  }

  return (
    <figure className={["flex flex-col gap-1", className].filter(Boolean).join(" ")}>
      <svg
        viewBox={`${-S} ${-S} ${2 * S} ${2 * S}`}
        role="img"
        aria-label={`${label}. ${rows.length} stations; the station list has the same entries.`}
        className="h-auto w-full bg-abyss text-foam"
        onPointerMove={onPointerMove}
        onPointerLeave={() => setCursor(undefined)}
      >
        <clipPath id="fathom-map-frame">
          {round ? <circle r={S} /> : <rect x={-S} y={-S} width={2 * S} height={2 * S} />}
        </clipPath>
        <g clipPath="url(#fathom-map-frame)" fill="none" strokeLinejoin="round">
          {shade.map((s, i) => (
            <path key={i} d={s.d} fill="black" stroke="none" opacity={0.12 * s.level} />
          ))}
          <path d={base.graticule} stroke="var(--color-line)" strokeWidth={0.6} />
          <path d={base.parallels} stroke="var(--color-line)" strokeWidth={1} strokeDasharray="6 4" />
          <path d={base.coast} stroke="currentColor" strokeWidth={1} opacity={0.8} />
          <path d={base.fields} stroke="var(--color-muted)" strokeWidth={0.8} opacity={0.6} />
          <path d={rings} stroke="var(--color-amber)" strokeWidth={0.8} strokeDasharray="3 3" />
          {selectedPath ? (
            <path
              d={toPathData(selectedPath.flatMap((run) => projectLine(projection, run)), S)}
              stroke="var(--color-amber)"
              strokeWidth={2}
            />
          ) : null}
          {rows.map((row) => {
            const loc = row.location
            if (loc.kind === "unknown") return null
            const isSelected = row.key === selectedKey
            const select = () => onSelect?.(row)
            if (loc.kind === "area") {
              return (
                <path
                  key={row.key}
                  d={line(boxOutline(loc.bounds, 0.5)) + "Z"}
                  fill="currentColor"
                  fillOpacity={row.fresh ? 0.25 : 0.1}
                  stroke={isSelected ? "var(--color-amber)" : "currentColor"}
                  strokeWidth={isSelected ? 2 : 1}
                  onClick={select}
                >
                  <title>{describeRow(row)}</title>
                </path>
              )
            }
            const q = project(projection, loc.position)
            if (!q) return null
            return (
              <circle
                key={row.key}
                cx={q.x * S}
                cy={q.y * S}
                r={isSelected ? 6 : 4}
                fill={isSelected ? "var(--color-amber)" : "currentColor"}
                fillOpacity={row.fresh ? 1 : 0.4}
                strokeDasharray={row.observation.predicted ? "2 2" : undefined}
                stroke="var(--color-ink)"
                onClick={select}
              >
                <title>{describeRow(row)}</title>
              </circle>
            )
          })}
          {homePoint ? (
            <path
              d={`M${homePoint.x * S - 6} ${homePoint.y * S}h12M${homePoint.x * S} ${homePoint.y * S - 6}v12`}
              stroke="var(--color-amber)"
              strokeWidth={2}
            >
              <title>Home</title>
            </path>
          ) : null}
        </g>
        {round ? <circle r={S} fill="none" stroke="var(--color-line)" /> : null}
      </svg>
      <figcaption className="text-xs tabular-nums text-muted" aria-live="off">
        {cursor
          ? `${cursor.position.lat.toFixed(3)}, ${cursor.position.lon.toFixed(3)} ${toLocator(cursor.position, 3)}` +
            (cursor.distanceKm !== undefined
              ? ` · ${formatDistance(cursor.distanceKm, distanceUnit)} · ${formatBearing(cursor.bearing)}`
              : "")
          : "\u00a0"}
        {coastline ? <span className="float-right">{BASE_ATTRIBUTION}</span> : null}
      </figcaption>
    </figure>
  )
}
