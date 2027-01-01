import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode } from "react"

import { cellHalves, cellPaint, describeCell, DEFAULT_CELL_STYLE, type CellPrecision, type CellState, type CellStyle } from "./cells.ts"
import { BASE_ATTRIBUTION, coastlines } from "./coastline.ts"
import { lunarLook, lunarPosition, type LunarLook } from "./moon.ts"
import { layerHelp, layerOf } from "./layer-keys.ts"
import { arrowHead, dashes, observationShapes } from "./overlays.ts"
import { trafficPaths, type TrafficKind } from "./paths.ts"
import { byRank, groupMarkers } from "./groups.ts"
import { DEFAULT_PINS, pinColor } from "./pins.ts"
import { borders, TIMEZONES_ATTRIBUTION, timezoneBorders, type Region } from "./places.ts"
import { DEFAULT_DISPLAY, gridLabels, nightLayers, ringDistances, SQUARES_ZOOM, viewBounds, type LineKind, type MapDisplay } from "./display.ts"
import { greatCirclePath, parseLocator, solarPosition, toLocator, type LatLon } from "./geo.ts"
import {
  boxOutline,
  fromHome,
  graticule,
  maidenheadLines,
  majorParallels,
  darkPath,
  project,
  projectLine,
  rangeRings,
  toPathData,
  unproject,
  type Point,
  type Projection,
} from "./projection.ts"
import { WHOLE_MAP, gestureView, keyMove, viewBox, viewToMap, zoomAt, type ViewState } from "./view.ts"
import type { Backdrop } from "./street-map.tsx"
import { describeRow, formatBearing, formatDistance, type StationRow } from "./stations.ts"

/** Projected units are scaled to this many SVG units. */
const S = 500
/** Markers this near each other can be joined, in the pixels of the usual size. */
const GROUP_PX = 14
/** Decimals of those units, fine enough for the closest view. */
const DIGITS = 4

/** An area to outline, such as whom a CQ is for. */
export interface OutlinedArea {
  title: string
  edge: readonly (readonly LatLon[])[]
  /** CSS colour. */
  color: string
}

/** One region and how to paint it. */
export interface PaintedRegion {
  region: Region
  title: string
  /** CSS colour. */
  color: string
  /** 0 to 1. */
  opacity: number
}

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
  /**
   * Lines, rings, night shading, labels, sun, moon and cell colours in one
   * value, as `DisplayPanel` edits it. It replaces the separate props for these.
   */
  display?: MapDisplay
  /** Mark where the Moon is overhead at `utc`; its title gives azimuth and elevation from home. */
  moon?: boolean
  /**
   * Regions to color, such as states by what is still needed, from `states()`
   * or `countries()`. Drawn under the cells. The title is their spoken name, so
   * say the status there too. Keep the array between renders.
   */
  regions?: readonly PaintedRegion[]
  /** A street map under everything, from `useStreetMap`. Mercator maps only. */
  backdrop?: Backdrop
  /** Areas drawn as an outline only, over the cells and under the stations. */
  areas?: readonly OutlinedArea[]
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
  /**
   * A picture for a station at a reported point, such as an `<svg>` icon, in
   * place of the dot. Draw it around 0, 0, up to 16 units across.
   */
  picture?: (row: StationRow) => ReactNode
  /**
   * Called with the locator under a resting mouse, at `cellPrecision`
   * characters, and with nothing as it leaves. A finger or a key has the click.
   */
  onHoverCell?: (locator: string | undefined) => void
  /** Called as a mouse, pen or finger comes onto a marker, and with nothing as it leaves. */
  onHover?: (row: StationRow | undefined) => void
  /**
   * What a marker belongs to, such as its entity. Markers of one that lie on
   * each other are drawn as one with their number, which `onGroup` opens.
   * Keep the function between renders. Without it every marker is drawn.
   */
  groupBy?: (row: StationRow) => string | undefined
  /** The operator chose a number on the map: all stations it stands for, the top one first. */
  onGroup?: (rows: StationRow[]) => void
  /** Zoom and centre. Omit to let the map keep its own. */
  view?: ViewState
  /** Called when the operator zooms or pans by wheel or keyboard. */
  onViewChange?: (view: ViewState) => void
  /**
   * Layers that the keys 1 to 9 turn on and off while the map has the focus,
   * in this order. Show the numbers beside your own switches.
   */
  layers?: readonly MapLayerKey[]
  distanceUnit?: "km" | "mi"
  label?: string
  className?: string
}

/** A layer of the app's own that has a key on the map. */
export interface MapLayerKey {
  name: string
  toggle: () => void
}

interface Cursor {
  position: LatLon
  distanceKm?: number
  bearing?: number
}

const NO_REGIONS: readonly PaintedRegion[] = []
const NO_AREAS: readonly OutlinedArea[] = []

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
  coastline: plainCoast = true,
  maidenhead: plainGrid = true,
  graticuleDeg: plainSpacing = 30,
  majorParallels: plainParallels = false,
  rangeRingsKm: plainRings = [],
  display,
  moon: plainMoon = false,
  regions = NO_REGIONS,
  backdrop: givenBackdrop,
  areas = NO_AREAS,
  cells = [],
  cellStyle: plainCells = DEFAULT_CELL_STYLE,
  onInspectCell,
  cellPrecision = 4,
  selectedKey,
  onSelect,
  onHover,
  picture,
  onHoverCell,
  groupBy,
  onGroup,
  view: controlledView,
  onViewChange,
  layers = [],
  distanceUnit = "km",
  label = "Station map",
  className,
}: MapViewProps) {
  const coastline = display ? display.lines.coast.on : plainCoast
  const showCountries = display?.lines.countries.on ?? false
  const showStates = display?.lines.states.on ?? false
  const showZones = display?.lines.zones.on ?? false
  const maidenhead = display ? display.lines.grid.on : plainGrid
  const graticuleDeg = display ? (display.lines.meridians.on ? display.spacingDeg : 0) : plainSpacing
  const showParallels = display ? display.lines.parallels.on : plainParallels
  const rangeRingsKm = display ? (display.lines.rings.on ? ringDistances(display.ringsKm) : []) : plainRings
  const moon = display ? display.moon : plainMoon
  const cellStyle = display ? { fillOpacity: display.cells.fillOpacity, gridOpacity: display.lines.grid.opacity, colors: display.cells.colors } : plainCells
  const night = display?.night ?? DEFAULT_DISPLAY.night
  const drawn = (kind: LineKind) => {
    const style = (display ?? DEFAULT_DISPLAY).lines[kind]
    return { stroke: style.color, strokeWidth: style.width, opacity: kind === "grid" ? cellStyle.gridOpacity : style.opacity }
  }
  const pins = display?.pins ?? DEFAULT_PINS
  const [cursor, setCursor] = useState<Cursor>()
  const [ownView, setOwnView] = useState<ViewState>(WHOLE_MAP)
  const view = controlledView ?? ownView
  const setView = (next: ViewState) => {
    if (!controlledView) setOwnView(next)
    onViewChange?.(next)
  }
  // Pins and markers keep their screen size as the map zooms.
  const px = 1 / view.zoom
  const line = (points: readonly LatLon[]) => toPathData(projectLine(projection, points), S, DIGITS)
  const utcMs = utc?.getTime()

  const base = useMemo(() => {
    const ln = (points: readonly LatLon[]) => toPathData(projectLine(projection, points), S, DIGITS)
    return {
      coast: coastline ? coastlines().map(ln).join("") : "",
      countries: showCountries ? borders("countries").map(ln).join("") : "",
      states: showStates ? borders("states").map(ln).join("") : "",
      zones: showZones ? timezoneBorders().map(ln).join("") : "",
      graticule: graticuleDeg > 0 ? graticule(graticuleDeg).map(ln).join("") : "",
      fields: maidenhead ? maidenheadLines(1).map(ln).join("") : "",
      parallels: showParallels ? majorParallels().map((p) => ln(p.line)).join("") : "",
    }
  }, [projection, coastline, showCountries, showStates, showZones, graticuleDeg, maidenhead, showParallels])

  const painted = useMemo(
    () =>
      regions.map(({ region, ...paint }) => ({
        ...paint,
        code: region.code || region.name,
        // An outline that is cut by the edge of the map has no inside to fill.
        d: region.rings
          .map((ring) => projectLine(projection, [...ring, ring[0]]))
          .filter((runs) => runs.length === 1)
          .map((runs) => `${toPathData(runs, S, DIGITS)}Z`)
          .join(""),
      })),
    [projection, regions],
  )

  const outlined = useMemo(
    () => areas.map(({ edge, ...area }) => ({ ...area, d: edge.map((line) => toPathData(projectLine(projection, line), S, DIGITS)).join("") })),
    [projection, areas],
  )

  const shade = useMemo(() => {
    if (utcMs === undefined) return []
    return nightLayers(night).map(({ below, opacity }) => ({ opacity, d: darkPath(projection, new Date(utcMs), below, S) }))
  }, [projection, utcMs, night])

  // Close in, the squares inside each field. The lines beside the view are not made.
  const close = view.zoom >= SQUARES_ZOOM
  const squares = useMemo(() => {
    const box = maidenhead && close ? viewBounds(projection, view) : undefined
    if (!box) return ""
    const parts = box.east > 180 ? [{ ...box, east: 180 }, { ...box, west: -180, east: box.east - 360 }] : box.west < -180 ? [{ ...box, west: -180 }, { ...box, west: box.west + 360, east: 180 }] : [box]
    return parts.flatMap((p) => maidenheadLines(2, p)).map((points) => toPathData(projectLine(projection, points), S, DIGITS)).join("")
  }, [projection, maidenhead, close, view])
  const labels = useMemo(() => (display?.gridLabels ? gridLabels(projection, view) : []), [display?.gridLabels, projection, view])
  const sunPoint = display?.sun && utc ? project(projection, solarPosition(utc).subsolar) : undefined

  const inCells = useMemo(() => new Set(cells.flatMap((c) => c.stations.map((s) => s.key))), [cells])

  const rings = home && rangeRingsKm.length ? rangeRings(home, rangeRingsKm).map(line).join("") : ""
  const selected = rows.find((r) => r.key === selectedKey)
  const selectedPath =
    home && selected && selected.location.kind !== "unknown"
      ? greatCirclePath(home, selected.location.position)
      : undefined
  // Only for a map with display settings, where they can be turned off.
  const traffic = useMemo(() => {
    const kinds = display ? (["heard", "others", "own"] as TrafficKind[]).filter((kind) => display.lines[kind].on) : []
    return trafficPaths(rows, { home, kinds }).map((p) => ({ ...p, runs: (greatCirclePath(p.from, p.to) ?? []).flatMap((run) => projectLine(projection, run)) }))
  }, [rows, home, projection, display])
  const groups = useMemo(() => (groupBy ? groupMarkers(rows, projection, (GROUP_PX * px) / S, groupBy) : []), [rows, projection, px, groupBy])
  const markers = useMemo(() => {
    const under = new Set(groups.flatMap((g) => g.rows.slice(1).map((r) => r.key)))
    return byRank(rows).filter((r) => r.key === selectedKey || !under.has(r.key))
  }, [rows, groups, selectedKey])
  const homePoint = home ? project(projection, home) : undefined
  const moonMark = useMemo(() => {
    if (!moon || utcMs === undefined) return undefined
    const at = new Date(utcMs)
    const point = project(projection, lunarPosition(at).sublunar)
    if (!point) return undefined
    return { point, title: moonTitle(home ? lunarLook(home, at) : undefined) }
  }, [moon, utcMs, projection, home])
  const round = projection.kind === "azimuthal"
  const backdrop = round ? undefined : givenBackdrop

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
    if (event.pointerType === "mouse" && !gesture.current) rest(toLocator(position, (cellPrecision / 2) as 1 | 2 | 3))
  }

  // Only a mouse that stays in a cell for a moment asks about it.
  const resting = useRef<{ locator?: string; timer?: ReturnType<typeof setTimeout> }>({})
  function rest(locator: string | undefined) {
    if (!onHoverCell || resting.current.locator === locator) return
    clearTimeout(resting.current.timer)
    resting.current = { locator, timer: setTimeout(() => onHoverCell(locator), locator ? 300 : 0) }
  }
  useEffect(() => () => clearTimeout(resting.current.timer), [])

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
    // A browser's own shortcuts, such as Ctrl and 1, are not for the map.
    if (event.ctrlKey || event.altKey || event.metaKey) return
    const layer = layerOf(event.key, layers)
    if (layer) {
      event.preventDefault()
      if (!event.repeat) layer.toggle()
      return
    }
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
        aria-label={`${label}. ${rows.length} stations; the station list has the same entries. Drag or arrow keys pan; pinch, wheel, plus and minus zoom; 0 shows the whole map.${layerHelp(layers)}`}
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
          rest(undefined)
          // A press that leaves before it became a drag will not see its release.
          if (!gesture.current?.moved) onPointerEnd(event)
        }}
      >
        <clipPath id="fathom-map-frame">
          {round ? <circle r={S} /> : <rect x={-S} y={-S} width={2 * S} height={2 * S} />}
        </clipPath>
        <g clipPath="url(#fathom-map-frame)" fill="none" strokeLinejoin="round">
          {backdrop ? (
            <>
              {/* Where a tile is missing, the coarse coast still shows. */}
              <path vectorEffect="non-scaling-stroke" d={base.coast} {...drawn("coast")} />
              <g data-backdrop pointerEvents="none" aria-hidden>
                {backdrop.images.map((t) => (
                  <image key={`${t.z}/${t.x}/${t.y}:${t.left}`} href={t.href} x={(t.left - t.size * backdrop.bleed) * S} y={(t.top - t.size * backdrop.bleed) * S} width={t.size * (1 + 2 * backdrop.bleed) * S} height={t.size * (1 + 2 * backdrop.bleed) * S} preserveAspectRatio="none" />
                ))}
                {backdrop.brightness !== 1 ? <rect x={-S} y={-S} width={2 * S} height={2 * S} fill={backdrop.brightness < 1 ? "black" : "white"} opacity={Math.min(0.7, Math.abs(1 - backdrop.brightness))} /> : null}
              </g>
            </>
          ) : null}
          {shade.map((s, i) => (
            <path key={i} vectorEffect="non-scaling-stroke" d={s.d} fillRule="evenodd" fill="black" stroke="none" opacity={s.opacity} />
          ))}
          {painted.map((r) => (
            <path key={`region:${r.code}`} data-region={r.code} d={r.d} fillRule="evenodd" fill={r.color} fillOpacity={r.opacity} stroke="none">
              <title>{r.title}</title>
            </path>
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
          <path vectorEffect="non-scaling-stroke" d={base.graticule} {...drawn("meridians")} />
          <path vectorEffect="non-scaling-stroke" d={base.parallels} {...drawn("parallels")} strokeDasharray="6 4" />
          <path vectorEffect="non-scaling-stroke" d={base.states} {...drawn("states")} />
          <path vectorEffect="non-scaling-stroke" d={base.countries} {...drawn("countries")} />
          <path vectorEffect="non-scaling-stroke" d={base.zones} {...drawn("zones")} strokeDasharray="8 3" />
          {backdrop ? null : <path vectorEffect="non-scaling-stroke" d={base.coast} {...drawn("coast")} />}
          {backdrop?.labels.map((l) => (
            <text key={`name:${l.name}:${l.x}`} x={l.x * S} y={l.y * S} fontSize={l.size * px} textAnchor="middle" dominantBaseline="central" fill={backdrop.ink} stroke={backdrop.halo} strokeWidth={3 * px} paintOrder="stroke" pointerEvents="none" aria-hidden>
              {l.name}
            </text>
          ))}
          <path vectorEffect="non-scaling-stroke" d={base.fields} {...drawn("grid")} />
          {squares ? <path vectorEffect="non-scaling-stroke" d={squares} {...drawn("grid")} strokeWidth={drawn("grid").strokeWidth / 2} /> : null}
          {labels.map((l) => (
            <text key={l.locator} x={l.at.x * S} y={l.at.y * S} fontSize={(l.locator.length === 2 ? 14 : 16) * px} textAnchor="middle" dominantBaseline="central" fill={drawn("grid").stroke} opacity={drawn("grid").opacity} pointerEvents="none" aria-hidden>
              {l.locator}
            </text>
          ))}
          <path vectorEffect="non-scaling-stroke" d={rings} {...drawn("rings")} strokeDasharray="3 3" />
          {pins.squares ? rows.map((row) => {
            if (row.location.kind !== "point") return null
            const cell = parseLocator(toLocator(row.location.position, ((display?.cells.precision ?? 4) / 2) as 1 | 2 | 3))
            return cell ? <path key={`square:${row.key}`} vectorEffect="non-scaling-stroke" d={line(boxOutline(cell.bounds, 0.5)) + "Z"} stroke={pinColor(row.observation, pins)} strokeOpacity={0.6} fill={pinColor(row.observation, pins)} fillOpacity={0.08} pointerEvents="none" /> : null
          }) : null}
          {outlined.map((a) => (
            <g key={`area:${a.title}`} data-area={a.title} stroke={a.color} pointerEvents="none">
              <title>{a.title}</title>
              <path vectorEffect="non-scaling-stroke" d={a.d} strokeWidth={6} strokeOpacity={0.25} />
              <path vectorEffect="non-scaling-stroke" d={a.d} strokeWidth={1.5} />
            </g>
          ))}
          {traffic.map(({ key, kind, estimated, title, runs }) => {
            const { dash, moving } = display!.lines[kind]
            const head = arrowHead(runs.at(-1) ?? [], (8 * px) / S)
            return (
              <g key={`traffic:${key}`} data-traffic={kind} {...drawn(kind)} pointerEvents="none">
                <title>{title}</title>
                <path
                  vectorEffect="non-scaling-stroke"
                  d={toPathData(runs, S, DIGITS)}
                  // An end that was worked out is never a solid line.
                  strokeDasharray={estimated || dash === "dotted" ? "2 6" : dash === "dashed" || moving ? "8 8" : undefined}
                  className={moving ? "fathom-map-moving" : undefined}
                />
                {head ? <path vectorEffect="non-scaling-stroke" d={toPathData([head], S, DIGITS)} /> : null}
              </g>
            )
          })}
          {selectedPath && (display?.lines.path.on ?? true) ? (
            <path
              vectorEffect="non-scaling-stroke"
              d={toPathData(selectedPath.flatMap((run) => projectLine(projection, run)), S, DIGITS)}
              {...drawn("path")}
            />
          ) : null}
          {rows.map((row) => {
            const { path, footprint } = observationShapes(row.observation)
            if (path.length < 2 && !footprint) return null
            const style = row.observation.style
            const color = pinColor(row.observation, pins)
            const opacity = style?.opacity ?? (row.fresh ? 0.9 : 0.4)
            const runs = projectLine(projection, path)
            const head = style?.arrow ? arrowHead(runs.at(-1) ?? [], (9 * px) / S) : undefined
            return (
              <g key={`shape:${row.key}`} stroke={color} strokeOpacity={opacity} pointerEvents="none">
                {path.length > 1 ? (
                  <path
                    vectorEffect="non-scaling-stroke"
                    d={toPathData(runs, S, DIGITS)}
                    strokeWidth={style?.width ?? (row.key === selectedKey ? 2 : 1.2)}
                    strokeDasharray={dashes(row.observation)}
                  />
                ) : null}
                {head ? (
                  <path vectorEffect="non-scaling-stroke" d={toPathData([head], S, DIGITS)} strokeWidth={style?.width ?? 1.2} />
                ) : null}
                {footprint ? (
                  <path
                    vectorEffect="non-scaling-stroke"
                    d={toPathData(projectLine(projection, footprint), S, DIGITS)}
                    strokeWidth={style?.width ?? 1}
                    strokeDasharray={dashes(row.observation, true)}
                  />
                ) : null}
              </g>
            )
          })}
          {markers.map((row) => {
            const loc = row.location
            if (loc.kind === "unknown") return null
            const isSelected = row.key === selectedKey
            const { style, text } = row.observation
            const color = pinColor(row.observation, pins)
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
                  // A coloured cell already shows this grid, so only the pointer meets it.
                  fillOpacity={inCells.has(row.key) || style?.hollow ? 0 : row.fresh ? 0.25 : 0.1}
                  stroke={isSelected ? "var(--color-amber)" : inCells.has(row.key) ? "none" : color}
                  strokeWidth={isSelected ? 2 : 1}
                  strokeDasharray={row.observation.estimated ? "4 3" : undefined}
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
            const image = picture?.(row)
            const r = (image ? (isSelected ? 20 : 17) : isSelected ? 6 : (style?.size ?? 4)) * px
            return (
              <g key={row.key} {...events}>
                {/* A small marker is hard to hit, so the area around it counts too. */}
                {onHover ? <circle cx={x} cy={y} r={r + 8 * px} fill="none" pointerEvents="all" /> : null}
                {image ? (
                  <g transform={`translate(${x} ${y}) scale(${1.5 * px * (isSelected ? 1.2 : 1)})`} color={isSelected ? "var(--color-amber)" : color} opacity={row.fresh ? 1 : 0.5}>
                    <circle r={11} fill="var(--color-panel)" stroke="currentColor" strokeWidth={isSelected ? 2 : 1} strokeDasharray={row.observation.predicted || row.observation.estimated ? "2 2" : undefined} />
                    {image}
                  </g>
                ) : null}
                {image ? null : <circle
                  vectorEffect="non-scaling-stroke"
                  cx={x}
                  cy={y}
                  r={r}
                  fill={isSelected ? "var(--color-amber)" : color}
                  fillOpacity={style?.hollow ? 0 : row.fresh ? 1 : 0.4}
                  strokeDasharray={row.observation.predicted || row.observation.estimated ? "2 2" : undefined}
                  stroke={style?.hollow ? color : "var(--color-ink)"}
                />}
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
          {markers.map((row) => {
            const { style } = row.observation
            const q = style?.ring && row.location.kind !== "unknown" ? project(projection, row.location.position) : undefined
            return q ? <circle key={`ring:${row.key}`} vectorEffect="non-scaling-stroke" cx={q.x * S} cy={q.y * S} r={10 * px} stroke={style!.ring} strokeWidth={2} pointerEvents="none" /> : null
          })}
          {groups.map((g) => {
            const x = g.at.x * S + 14 * px
            const y = g.at.y * S - 14 * px
            const names = g.rows.map((r) => r.observation.label)
            return (
              <g
                key={`group:${g.top.key}`}
                data-group={g.rows.length}
                className="cursor-pointer"
                pointerEvents="all"
                onClick={(event) => {
                  event.stopPropagation()
                  onGroup?.(g.rows)
                }}
              >
                <title>{`${names.slice(0, 8).join(", ")}${names.length > 8 ? ` and ${names.length - 8} more` : ""}`}</title>
                <circle cx={x} cy={y} r={13 * px} fill="var(--color-panel)" stroke="var(--color-ink)" strokeWidth={px} />
                <text x={x} y={y} fontSize={17 * px} textAnchor="middle" dominantBaseline="central" fill="var(--color-ink)" stroke="none">{g.rows.length > 99 ? "99+" : g.rows.length}</text>
              </g>
            )
          })}
          {sunPoint ? (
            <g pointerEvents="all">
              <circle vectorEffect="non-scaling-stroke" cx={sunPoint.x * S} cy={sunPoint.y * S} r={6 * px} fill="var(--color-amber)" stroke="var(--color-ink)" strokeWidth={1}>
                <title>Sun overhead</title>
              </circle>
            </g>
          ) : null}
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
        {coastline || showZones || backdrop ? <span className="float-right">{[coastline && BASE_ATTRIBUTION, backdrop?.attribution, showZones && TIMEZONES_ATTRIBUTION].filter(Boolean).join(" · ")}</span> : null}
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
