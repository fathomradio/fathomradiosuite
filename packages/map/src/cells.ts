/**
 * Maidenhead cells coloured by what happened in them: contacts from the log
 * (worked, confirmed) and live traffic (CQ, directed CQ, DX calls, other
 * conversations, the operator's own traffic). Pure data: no DOM, no
 * network, no radio. A headless process can build the same cells.
 *
 * A cell holds both a log status and a live status. The map splits such a
 * cell diagonally, log in the lower-left half and live in the upper-right,
 * so neither hides the other. Live traffic fades with age and drops out
 * past the live horizon.
 *
 * Precision is never invented. A locator coarser than the grid in use is
 * kept as its own coarser cell; a reported coordinate is placed in the cell
 * that contains it and marked as a point.
 */

import { type Bounds, type BearingUndefined, type LatLon, parseLocator, path, toLocator } from "./geo.ts"
import { locate, observationTime, type MapObservation } from "./stations.ts"

/** Live traffic, in the order a cell shows it when several apply (first wins). */
export const LIVE_KINDS = ["own", "directed-cq", "cq", "dx", "conversation"] as const
export type LiveKind = (typeof LIVE_KINDS)[number]

/** Log status, strongest first. */
export const LOG_KINDS = ["confirmed", "worked"] as const
export type LogKind = (typeof LOG_KINDS)[number]

/** Which data the map shows: the log, live traffic, or both. */
export type CellMode = "log" | "live" | "combined"

/** Characters of locator per cell: field, square or subsquare. */
export type CellPrecision = 2 | 4 | 6

export const CELL_LABELS: Record<LiveKind | LogKind | "home", string> = {
  home: "home",
  own: "own traffic",
  "directed-cq": "directed CQ",
  cq: "CQ",
  dx: "DX call",
  conversation: "other conversation",
  confirmed: "confirmed",
  worked: "worked",
}

/** Default colours, as CSS. Apps may pass their own. */
export const CELL_COLORS: Record<LiveKind | LogKind | "home", string> = {
  home: "var(--color-amber)",
  own: "var(--color-amber)",
  "directed-cq": "#c084fc",
  cq: "#4ade80",
  dx: "#f87171",
  conversation: "#60a5fa",
  confirmed: "#22d3ee",
  worked: "var(--color-muted)",
}

/** One observation inside a cell. */
export interface CellStation {
  /** `layer` and `sourceId`. */
  key: string
  label: string
  layer: string
  /** What it counts as in this cell. */
  status: LiveKind | LogKind
  /** UTC milliseconds, when readable. */
  observedAt?: number
  ageSeconds?: number
  /** Where its position came from: a coordinate, or a locator of this length. */
  precision: "point" | CellPrecision | 8
  source?: string
  predicted?: boolean
  /** The position was not reported. */
  estimated?: boolean
}

export interface CellState {
  /** The cell's locator, such as `FN31` (upper-case field, lower-case subsquare). */
  locator: string
  /** Characters of locator: 2, 4 or 6. Can be coarser than the grid in use. */
  precision: CellPrecision
  bounds: Bounds
  center: LatLon
  /** The operator's own cell. */
  home: boolean
  /** Strongest log status, in log or combined mode. */
  log?: LogKind
  /** Strongest live status within the horizon, in live or combined mode. */
  live?: LiveKind
  /** Age of the newest live observation, seconds. */
  liveAgeSeconds?: number
  /** 1 for brand new live traffic, down to `minFade` at the horizon. */
  liveFade?: number
  /** Log and live both present: draw the cell split diagonally. */
  split: boolean
  /** Every observation that counts in the cell, newest first. */
  stations: CellStation[]
}

export interface CellOptions {
  /** Current UTC time, milliseconds. */
  now: number
  mode?: CellMode
  /** Grid in use. Default 4 (squares such as `FN31`). */
  precision?: CellPrecision
  /** The operator's position; its cell is marked as home. */
  home?: LatLon
  /** Live traffic older than this drops out, seconds. Default 15 minutes. */
  liveHorizonSeconds?: number
  /** Opacity factor for live traffic at the horizon, 0 to 1. Default 0.2. */
  minFade?: number
  /** Layers that hold log contacts. Default `["worked"]`. */
  logLayers?: readonly string[]
}

/** What an observation counts as, or undefined when it is neither log nor live. */
export function observationStatus(
  observation: MapObservation,
  logLayers: readonly string[] = ["worked"],
): LiveKind | LogKind | undefined {
  if (logLayers.includes(observation.layer)) return observation.confirmed ? "confirmed" : "worked"
  return observation.traffic
}

/** The cell an observation falls in, at most `precision` characters. */
function cellOf(
  observation: MapObservation,
  precision: CellPrecision,
): { locator: string; precision: CellStation["precision"] } | undefined {
  const location = locate(observation)
  if (location.kind === "unknown") return undefined
  if (location.kind === "point") {
    return { locator: toLocator(location.position, (precision / 2) as 1 | 2 | 3), precision: "point" }
  }
  const own = location.locator.length as CellPrecision | 8
  return { locator: location.locator.slice(0, Math.min(own, precision)), precision: own }
}

/**
 * Build the cells to draw. Observations with no position, and those that
 * are neither log nor live, are left out: they stay in the station list.
 * Cells sort by locator.
 */
export function buildCells(observations: Iterable<MapObservation>, options: CellOptions): CellState[] {
  const mode = options.mode ?? "combined"
  const precision = options.precision ?? 4
  const horizon = options.liveHorizonSeconds ?? 900
  const minFade = clamp01(options.minFade ?? 0.2)
  const logLayers = options.logLayers ?? ["worked"]
  const cells = new Map<string, CellState>()

  const cellFor = (locator: string): CellState | undefined => {
    let cell = cells.get(locator)
    if (cell) return cell
    const parsed = parseLocator(locator)
    if (!parsed) return undefined
    cell = {
      locator: parsed.locator,
      precision: parsed.locator.length as CellPrecision,
      bounds: parsed.bounds,
      center: parsed.center,
      home: false,
      split: false,
      stations: [],
    }
    cells.set(locator, cell)
    return cell
  }

  // One report per layer and source ID: the newest, as in the station list.
  const newest = new Map<string, { observation: MapObservation; at: number | undefined }>()
  for (const observation of observations) {
    const key = `${observation.layer}\u0000${observation.sourceId}`
    const at = observationTime(observation.observedAt)
    const held = newest.get(key)
    if (!held || (at !== undefined && (held.at === undefined || at > held.at))) newest.set(key, { observation, at })
  }

  for (const [key, { observation, at }] of newest) {
    const status = observationStatus(observation, logLayers)
    if (!status) continue
    const isLog = (LOG_KINDS as readonly string[]).includes(status)
    if (isLog && mode === "live") continue
    if (!isLog && mode === "log") continue
    const age = at === undefined ? undefined : Math.max(0, (options.now - at) / 1000)
    // Live traffic needs a readable time inside the horizon.
    if (!isLog && (age === undefined || age > horizon)) continue
    const place = cellOf(observation, precision)
    if (!place) continue
    const cell = cellFor(place.locator)
    if (!cell) continue
    cell.stations.push({
      key,
      label: observation.label,
      layer: observation.layer,
      status,
      ...(at !== undefined ? { observedAt: at } : {}),
      ...(age !== undefined ? { ageSeconds: age } : {}),
      precision: place.precision,
      ...(observation.source ? { source: observation.source } : {}),
      ...(observation.predicted ? { predicted: true } : {}),
      ...(observation.estimated ? { estimated: true } : {}),
    })
    if (isLog) {
      const kind = status as LogKind
      if (!cell.log || LOG_KINDS.indexOf(kind) < LOG_KINDS.indexOf(cell.log)) cell.log = kind
    } else {
      const kind = status as LiveKind
      if (!cell.live || LIVE_KINDS.indexOf(kind) < LIVE_KINDS.indexOf(cell.live)) cell.live = kind
      if (age !== undefined && (cell.liveAgeSeconds === undefined || age < cell.liveAgeSeconds)) {
        cell.liveAgeSeconds = age
      }
    }
  }

  if (options.home) {
    const locator = toLocator(options.home, (precision / 2) as 1 | 2 | 3)
    const cell = cellFor(locator)
    if (cell) cell.home = true
  }

  for (const cell of cells.values()) {
    cell.split = cell.log !== undefined && cell.live !== undefined
    if (cell.liveAgeSeconds !== undefined) {
      const left = horizon > 0 ? 1 - cell.liveAgeSeconds / horizon : 1
      cell.liveFade = minFade + (1 - minFade) * clamp01(left)
    }
    cell.stations.sort((a, b) => (b.observedAt ?? -Infinity) - (a.observedAt ?? -Infinity) || a.key.localeCompare(b.key))
  }
  return [...cells.values()].sort((a, b) => a.locator.localeCompare(b.locator))
}

function clamp01(value: number): number {
  return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0
}

/** The two halves of a split cell: log lower-left, live upper-right. */
export function cellHalves(bounds: Bounds): { log: LatLon[]; live: LatLon[] } {
  const sw = { lat: bounds.south, lon: bounds.west }
  const se = { lat: bounds.south, lon: bounds.east }
  const nw = { lat: bounds.north, lon: bounds.west }
  const ne = { lat: bounds.north, lon: bounds.east }
  return { log: [sw, se, nw, sw], live: [ne, nw, se, ne] }
}

/** Fill and grid opacity, set apart from each other. */
export interface CellStyle {
  /** Fill opacity of a cell at full strength, 0 to 1. Default 0.35. */
  fillOpacity: number
  /** Opacity of the Maidenhead grid lines, 0 to 1. Default 0.6. */
  gridOpacity: number
  colors: Record<LiveKind | LogKind | "home", string>
}

export const DEFAULT_CELL_STYLE: CellStyle = {
  fillOpacity: 0.35,
  gridOpacity: 0.6,
  colors: CELL_COLORS,
}

/** What to fill each part of a cell with. */
export interface CellPaint {
  /** Whole-cell fill when the cell is not split. */
  whole?: { color: string; opacity: number }
  /** Halves when split. */
  log?: { color: string; opacity: number }
  live?: { color: string; opacity: number }
  /** Outline the home cell. */
  homeOutline?: string
}

export function cellPaint(cell: CellState, style: CellStyle = DEFAULT_CELL_STYLE): CellPaint {
  const fill = clamp01(style.fillOpacity)
  const paint: CellPaint = {}
  const log = cell.log ? { color: style.colors[cell.log], opacity: fill } : undefined
  const live = cell.live ? { color: style.colors[cell.live], opacity: fill * (cell.liveFade ?? 1) } : undefined
  if (cell.split && log && live) {
    paint.log = log
    paint.live = live
  } else if (log ?? live) {
    paint.whole = log ?? live
  }
  if (cell.home) paint.homeOutline = style.colors.home
  return paint
}

/** What the inspection card shows for a cell, populated or empty. */
export interface CellInspection {
  locator: string
  precision: CellPrecision
  center: LatLon
  bounds: Bounds
  distanceKm?: number
  bearing?: number
  bearingUndefined?: BearingUndefined
  /** The populated cell, when there is one. */
  cell?: CellState
}

/**
 * Inspect the cell at a position or locator. A populated cell is found in
 * `cells`; an empty one still gives its locator, centre, range and bearing.
 */
export function inspectCell(
  at: LatLon | string,
  cells: readonly CellState[],
  options: { home?: LatLon; precision?: CellPrecision } = {},
): CellInspection | undefined {
  const precision = options.precision ?? 4
  const locator = typeof at === "string" ? at.trim().slice(0, 6) : toLocator(at, (precision / 2) as 1 | 2 | 3)
  const parsed = parseLocator(locator)
  if (!parsed) return undefined
  // A coarser cell that holds this one counts too, such as `FN` around `FN31`.
  const cell =
    cells.find((c) => c.locator === parsed.locator) ??
    cells
      .filter((c) => parsed.locator.toUpperCase().startsWith(c.locator.toUpperCase()))
      .sort((a, b) => b.precision - a.precision)[0]
  const result: CellInspection = {
    locator: parsed.locator,
    precision: Math.min(parsed.locator.length, 6) as CellPrecision,
    center: parsed.center,
    bounds: parsed.bounds,
    ...(cell ? { cell } : {}),
  }
  if (options.home) {
    const route = path(options.home, parsed.center)
    result.distanceKm = route.distanceKm
    if (route.bearing !== undefined) result.bearing = route.bearing
    if (route.undefinedReason) result.bearingUndefined = route.undefinedReason
  }
  return result
}

/** Text a screen reader announces for a cell. Colour is never the only cue. */
export function describeCell(cell: CellState): string {
  const parts = [`grid ${cell.locator}`]
  if (cell.home) parts.push(CELL_LABELS.home)
  if (cell.log) parts.push(CELL_LABELS[cell.log])
  if (cell.live) {
    parts.push(`${CELL_LABELS[cell.live]}${cell.liveAgeSeconds !== undefined ? ` ${ageText(cell.liveAgeSeconds)} ago` : ""}`)
  }
  const count = cell.stations.length
  if (count) {
    const names = cell.stations.slice(0, 5).map((s) => s.label)
    parts.push(`${count} ${count === 1 ? "station" : "stations"}: ${names.join(", ")}${count > 5 ? ", …" : ""}`)
  }
  return parts.join(", ")
}

/** "a point" or "a 4-character locator". */
export function describePrecision(precision: CellStation["precision"]): string {
  return precision === "point" ? "reported coordinate" : `${precision}-character locator`
}

function ageText(seconds: number): string {
  if (seconds < 60) return `${Math.floor(seconds)} s`
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min`
  return `${Math.floor(seconds / 3600)} h`
}
