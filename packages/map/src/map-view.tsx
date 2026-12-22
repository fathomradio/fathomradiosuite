import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react"

import { cellHalves, cellPaint, describeCell, DEFAULT_CELL_STYLE, type CellPrecision, type CellState, type CellStyle } from "./cells.ts"
import { BASE_ATTRIBUTION, coastlines } from "./coastline.ts"
import { lunarLook, lunarPosition, type LunarLook } from "./moon.ts"
import { arrowHead, dashes, observationShapes, overlay } from "./overlays.ts"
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
import { WHOLE_MAP, gestureView, keyMove, viewBox, viewToMap, zoomAt, type ViewState } from "./view.ts"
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
  /** Mark where the Moon is overhead at `utc`; its title gives azimuth and elevation from home. */
  moon?: boolean
  /** Maidenhead cells from `buildCells`, drawn under the pins. */
  cells?: readonly CellState[]
  /** Cell colours, fill opacity and grid-line opacity, each set on its own. */
  cellStyle?: CellStyle
  /**
   * Called with the locator of the cell clicked, populated or empty, at
   * `cellPrecision` characters. A drag is not a click. Pair with `inspectCell`
   * and `CellCard`.
   */
  onInspectCell?: (locator: string) => void
  /** Characters of locator for `onInspectCell`. Default 4. */
  cellPrecision?: CellPrecision
  /** Shared with the station list. A selected row gets a path from home. */
  selectedKey?: string
  /** Selection only highlights. Tuning, pointing and logging are separate actions. */
  onSelect?: (row: StationRow) => void
  /** Called as a mouse, pen or finger comes onto a marker, and with nothing as it leaves. */
  onHover?: (row: StationRow | undefined) => void
  /** Zoom and centre. Omit to let the map keep its own. */
  view?: ViewState
  /** Called when the operator zooms or pans by wheel or keyboard. */
  onViewChange?: (view: ViewState) => void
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
  moon = false,
  cells = [],
  cellStyle = DEFAULT_CELL_STYLE,
  onInspectCell,
  cellPrecision = 4,
  selectedKey,
  onSelect,
  onHover,
  view: controlledView,
  onViewChange,
  distanceUnit = "km",
  label = "Station map",
  className,
}: MapViewProps) {
  const [cursor, setCursor] = useState<Cursor>()
  const [ownView, setOwnView] = useState<ViewState>(WHOLE_MAP)
  const view = controlledView ?? ownView
  const setView = (next: ViewState) => {
    if (!controlledView) setOwnView(next)
    onViewChange?.(next)
  }
  // Pins and markers keep their screen size as the map zooms.
  const px = 1 / view.zoom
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
  const moonMark = useMemo(() => {
    if (!moon || utcMs === undefined) return undefined
    const at = new Date(utcMs)
    const point = project(projection, lunarPosition(at).sublunar)
    if (!point) return undefined
    return { point, title: moonTitle(home ? lunarLook(home, at) : undefined) }
  }, [moon, utcMs, projection, home])
  const round = projection.kind === "azimuthal"

  // Drag and pinch. A press becomes a gesture only after it moves a few
  // pixels, so a click still selects a marker.
  const pointers = useRef(new Map<number, Point>())
  const gesture = useRef<{ start: ViewState; from: Map<number, Point>; moved: boolean }>(undefined)
  function fraction(event: PointerEvent<SVGSVGElement>): Point {
    const box = event.currentTarget.getBoundingClientRect()
    return { x: (event.clientX - box.left) / box.width, y: (event.clientY - box.top) / box.height }
  }
  function restartGesture() {
    gesture.current =
      pointers.current.size > 0 ? { start: view, from: new Map(pointers.current), moved: false } : undefined
  }
  // Set by a drag, cleared by the next press, so the click that ends a drag
  // does not inspect a cell.
  const dragged = useRef(false)
  function onPointerDown(event: PointerEvent<SVGSVGElement>) {
    if (event.pointerType === "mouse" && event.button !== 0) return
    dragged.current = false
    pointers.current.set(event.pointerId, fraction(event))
    restartGesture()
  }
  function onPointerEnd(event: PointerEvent<SVGSVGElement>) {
    if (!pointers.current.delete(event.pointerId)) return
    restartGesture()
  }
  function drag(event: PointerEvent<SVGSVGElement>) {
    const g = gesture.current
    if (!g || !pointers.current.has(event.pointerId)) return
    pointers.current.set(event.pointerId, fraction(event))
    const ids = [...g.from.keys()].filter((id) => pointers.current.has(id))
    const from = ids.map((id) => g.from.get(id) as Point)
    const to = ids.map((id) => pointers.current.get(id) as Point)
    if (!g.moved) {
      const box = event.currentTarget.getBoundingClientRect()
      const px = Math.max(...from.map((f, i) => Math.hypot((to[i].x - f.x) * box.width, (to[i].y - f.y) * box.height)))
      if (px < 4) return
      g.moved = true
      dragged.current = true
      event.currentTarget.setPointerCapture?.(event.pointerId)
    }
    setView(gestureView(g.start, from, to))
  }

  function onPointerMove(event: PointerEvent<SVGSVGElement>) {
    drag(event)
    const at = fraction(event)
    const q: Point = viewToMap(view, at.x, at.y)
    const position = unproject(projection, q)
    if (!position) return setCursor(undefined)
    setCursor(home ? { position, ...fromHome(home, position) } : { position })
  }

  // Wheel zoom needs a non-passive listener so the page does not scroll too.
  const svgRef = useRef<SVGSVGElement>(null)
  const wheelRef = useRef<(event: WheelEvent) => void>(undefined)
  useEffect(() => {
    wheelRef.current = (event: WheelEvent) => {
      const svg = svgRef.current
      if (!svg) return
      event.preventDefault()
      const box = svg.getBoundingClientRect()
      const anchor = viewToMap(view, (event.clientX - box.left) / box.width, (event.clientY - box.top) / box.height)
      setView(zoomAt(view, event.deltaY < 0 ? 1.25 : 0.8, anchor))
    }
  })
  useEffect(() => {
    const svg = svgRef.current
    if (!svg) return
    const listener = (event: WheelEvent) => wheelRef.current?.(event)
    svg.addEventListener("wheel", listener, { passive: false })
    return () => svg.removeEventListener("wheel", listener)
  }, [])

  // A click that was not a drag inspects the cell under it.
  function onClick(event: MouseEvent<SVGSVGElement>) {
    if (!onInspectCell || gesture.current?.moved || dragged.current) return
    const box = event.currentTarget.getBoundingClientRect()
    const q = viewToMap(view, (event.clientX - box.left) / box.width, (event.clientY - box.top) / box.height)
    const position = unproject(projection, q)
    if (position) onInspectCell(toLocator(position, (cellPrecision / 2) as 1 | 2 | 3))
  }

  function onKeyDown(event: KeyboardEvent<SVGSVGElement>) {
    const next = keyMove(view, event.key)
    if (!next) return
    event.preventDefault()
    setView(next)
  }

  return (
    <figure className={["flex flex-col gap-1", className].filter(Boolean).join(" ")}>
      <svg
        viewBox={viewBox(view, S)}
        role="img"
        tabIndex={0}
        aria-label={`${label}. ${rows.length} stations; the station list has the same entries. Drag or arrow keys pan; pinch, wheel, plus and minus zoom; 0 shows the whole map.`}
        ref={svgRef}
        onKeyDown={onKeyDown}
        onClick={onClick}
        className="h-auto w-full bg-abyss text-foam"
        style={{ touchAction: "none" }}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerEnd}
        onPointerCancel={onPointerEnd}
        onPointerLeave={(event) => {
          setCursor(undefined)
          // A press that leaves before it became a drag will not see its release.
          if (!gesture.current?.moved) onPointerEnd(event)
        }}
      >
        <clipPath id="fathom-map-frame">
          {round ? <circle r={S} /> : <rect x={-S} y={-S} width={2 * S} height={2 * S} />}
        </clipPath>
        <g clipPath="url(#fathom-map-frame)" fill="none" strokeLinejoin="round">
          {shade.map((s, i) => (
            <path key={i} vectorEffect="non-scaling-stroke" d={s.d} fill="black" stroke="none" opacity={0.12 * s.level} />
          ))}
          {cells.map((cell) => {
            const paint = cellPaint(cell, cellStyle)
            const outline = line(boxOutline(cell.bounds, 0.5)) + "Z"
            const halves = cell.split ? cellHalves(cell.bounds) : undefined
            return (
              <g key={`cell:${cell.locator}`}>
                <title>{describeCell(cell)}</title>
                {paint.whole ? (
                  <path d={outline} fill={paint.whole.color} fillOpacity={paint.whole.opacity} stroke="none" />
                ) : null}
                {halves && paint.log && paint.live ? (
                  <>
                    <path d={line(halves.log) + "Z"} fill={paint.log.color} fillOpacity={paint.log.opacity} stroke="none" />
                    <path d={line(halves.live) + "Z"} fill={paint.live.color} fillOpacity={paint.live.opacity} stroke="none" />
                  </>
                ) : null}
                {paint.homeOutline ? (
                  <path vectorEffect="non-scaling-stroke" d={outline} fill="none" stroke={paint.homeOutline} strokeWidth={1.5} />
                ) : null}
              </g>
            )
          })}
          <path vectorEffect="non-scaling-stroke" d={base.graticule} stroke="var(--color-line)" strokeWidth={0.6} />
          <path vectorEffect="non-scaling-stroke" d={base.parallels} stroke="var(--color-line)" strokeWidth={1} strokeDasharray="6 4" />
          <path vectorEffect="non-scaling-stroke" d={base.coast} stroke="currentColor" strokeWidth={1} opacity={0.8} />
          <path vectorEffect="non-scaling-stroke" d={base.fields} stroke="var(--color-muted)" strokeWidth={0.8} opacity={cellStyle.gridOpacity} />
          <path vectorEffect="non-scaling-stroke" d={rings} stroke="var(--color-amber)" strokeWidth={0.8} strokeDasharray="3 3" />
          {selectedPath ? (
            <path
              vectorEffect="non-scaling-stroke"
              d={toPathData(selectedPath.flatMap((run) => projectLine(projection, run)), S)}
              stroke="var(--color-amber)"
              strokeWidth={2}
            />
          ) : null}
          {rows.map((row) => {
            const { path, footprint } = observationShapes(row.observation)
            if (path.length < 2 && !footprint) return null
            const style = row.observation.style
            const color = style?.color ?? overlay(row.observation.layer)?.color ?? "currentColor"
            const opacity = style?.opacity ?? (row.fresh ? 0.9 : 0.4)
            const runs = projectLine(projection, path)
            const head = style?.arrow ? arrowHead(runs.at(-1) ?? [], (9 * px) / S) : undefined
            return (
              <g key={`shape:${row.key}`} stroke={color} strokeOpacity={opacity} pointerEvents="none">
                {path.length > 1 ? (
                  <path
                    vectorEffect="non-scaling-stroke"
                    d={toPathData(runs, S)}
                    strokeWidth={style?.width ?? (row.key === selectedKey ? 2 : 1.2)}
                    strokeDasharray={dashes(row.observation)}
                  />
                ) : null}
                {head ? (
                  <path vectorEffect="non-scaling-stroke" d={toPathData([head], S)} strokeWidth={style?.width ?? 1.2} />
                ) : null}
                {footprint ? (
                  <path
                    vectorEffect="non-scaling-stroke"
                    d={toPathData(projectLine(projection, footprint), S)}
                    strokeWidth={style?.width ?? 1}
                    strokeDasharray={dashes(row.observation, true)}
                  />
                ) : null}
              </g>
            )
          })}
          {rows.map((row) => {
            const loc = row.location
            if (loc.kind === "unknown") return null
            const isSelected = row.key === selectedKey
            const { style, text } = row.observation
            const color = style?.color ?? overlay(row.observation.layer)?.color ?? "currentColor"
            const events = {
              onClick: (event: MouseEvent) => {
                event.stopPropagation()
                onSelect?.(row)
              },
              onPointerEnter: () => onHover?.(row),
              onPointerLeave: () => onHover?.(undefined),
            }
            if (loc.kind === "area") {
              return (
                <path
                  vectorEffect="non-scaling-stroke"
                  key={row.key}
                  d={line(boxOutline(loc.bounds, 0.5)) + "Z"}
                  fill={color}
                  fillOpacity={row.fresh ? 0.25 : 0.1}
                  stroke={isSelected ? "var(--color-amber)" : color}
                  strokeWidth={isSelected ? 2 : 1}
                  {...events}
                >
                  <title>{describeRow(row)}</title>
                </path>
              )
            }
            const q = project(projection, loc.position)
            if (!q) return null
            const x = q.x * S
            const y = q.y * S
            const r = (isSelected ? 6 : (style?.size ?? 4)) * px
            return (
              <g key={row.key} {...events}>
                {/* A small marker is hard to hit, so the area around it counts too. */}
                {onHover ? <circle cx={x} cy={y} r={r + 8 * px} fill="none" pointerEvents="all" /> : null}
                <circle
                  vectorEffect="non-scaling-stroke"
                  cx={x}
                  cy={y}
                  r={r}
                  fill={isSelected ? "var(--color-amber)" : color}
                  fillOpacity={row.fresh ? 1 : 0.4}
                  strokeDasharray={row.observation.predicted ? "2 2" : undefined}
                  stroke="var(--color-ink)"
                />
                {text ? (
                  <text
                    x={x + r + 5 * px}
                    y={y}
                    fontSize={16 * px}
                    dominantBaseline="central"
                    fill={isSelected ? "var(--color-amber)" : color}
                    stroke="var(--color-abyss)"
                    strokeWidth={3 * px}
                    paintOrder="stroke"
                    pointerEvents="none"
                  >
                    {text}
                  </text>
                ) : null}
                <title>{describeRow(row)}</title>
              </g>
            )
          })}
          {moonMark ? (
            <circle
              vectorEffect="non-scaling-stroke"
              cx={moonMark.point.x * S}
              cy={moonMark.point.y * S}
              r={5 * px}
              fill="var(--color-foam)"
              stroke="var(--color-ink)"
              strokeWidth={1}
            >
              <title>{moonMark.title}</title>
            </circle>
          ) : null}
          {homePoint ? (
            <path
              vectorEffect="non-scaling-stroke"
              d={`M${homePoint.x * S - 6 * px} ${homePoint.y * S}h${12 * px}M${homePoint.x * S} ${homePoint.y * S - 6 * px}v${12 * px}`}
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

function moonTitle(look: LunarLook | undefined): string {
  if (!look) return "Moon overhead"
  const where = `azimuth ${look.azimuth.toFixed(0)}°, elevation ${look.elevation.toFixed(1)}° from home`
  if (look.belowHorizon) return `Moon overhead; below the horizon from home (${where})`
  return `Moon overhead; ${where}${look.low ? ", low" : ""}`
}
