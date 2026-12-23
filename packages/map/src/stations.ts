/**
 * Map observations and the station list built from them. Pure data: no DOM,
 * no network, no radio. A headless process can build the same rows the list
 * component renders.
 */

import {
  type Bounds,
  type BearingUndefined,
  type LatLon,
  isValidPosition,
  normalizeLon,
  parseLocator,
  path,
} from "./geo.ts"
import type { LiveKind } from "./cells.ts"

/** How an app draws one of its own items. Anything left out follows the layer. */
export interface ObservationStyle {
  /** A CSS color. */
  color?: string
  /** 0 to 1, for the line and the coverage circle. */
  opacity?: number
  /** Line width in screen pixels. */
  width?: number
  dash?: "solid" | "dashed" | "dotted"
  /** An arrowhead where the path ends. */
  arrow?: boolean
  /** A color for a ring around the marker, such as for a station the radio is on. */
  ring?: string
  /** Only the outline, such as for a station that is worked already. */
  hollow?: boolean
  /** Marker radius. The usual one is 4. */
  size?: number
}

/**
 * One thing to place on the map, as an app publishes it. Positions come from
 * a reported coordinate or a Maidenhead locator only. A callsign or prefix
 * never locates a station.
 */
export interface MapObservation {
  /** Stable ID from the publishing app, e.g. a spot or packet ID. */
  sourceId: string
  /** UTC time of the observation: a Date, epoch milliseconds or ISO 8601 with a zone. */
  observedAt: Date | number | string
  /** Layer the item belongs to, e.g. "cw-spots", "worked", "aprs". */
  layer: string
  /** Text to show, usually a callsign. */
  label: string
  /** A reported coordinate. Wins over the locator when both are valid. */
  position?: LatLon
  /** Uncertainty of `position`, kilometres. */
  precisionKm?: number
  /** A Maidenhead locator. Drawn as an area, not a point. */
  locator?: string
  /** Optional frequency, hertz. Shown only; selecting never tunes. */
  frequencyHz?: number
  /** Mode such as `CW`, `USB` or `FT8`, for coloring by mode. */
  mode?: string
  /** Band such as `20m`, for an item without a frequency. */
  band?: string
  /**
   * The position was not reported but found another way, such as in a callsign
   * lookup or the log. It is drawn dashed and named an estimate.
   */
  estimated?: boolean
  /** True for predictions, which are labelled apart from observations. */
  predicted?: boolean
  /** The publishing app, shown as the source. */
  source?: string
  /** A line to draw with the item, such as a satellite ground track. */
  path?: LatLon[]
  /** Radius of a coverage circle around `position`, kilometres along the ground. */
  footprintKm?: number
  /** Words drawn beside the marker. Too many of them hide the map. */
  text?: string
  /** Set by the app that draws the map. The station does not pass it on. */
  style?: ObservationStyle
  /**
   * What live traffic this is, for cell colouring: a CQ, a directed CQ, a DX
   * call, another conversation, or the operator's own traffic.
   */
  traffic?: LiveKind
  /** The station that this one was heard to call, for a line between them. */
  calling?: string
  /** Of markers that lie on each other the highest is on top. The usual one is 0. */
  rank?: number
  /** A log contact that is confirmed. Read only on log layers. */
  confirmed?: boolean
}

export type MapLocation =
  | { kind: "point"; position: LatLon; precisionKm?: number }
  | { kind: "area"; position: LatLon; bounds: Bounds; locator: string }
  | { kind: "unknown" }

/** Resolve where an observation is. Invalid input becomes `unknown`, never a guess. */
export function locate(observation: Pick<MapObservation, "position" | "precisionKm" | "locator">): MapLocation {
  if (isValidPosition(observation.position)) {
    const position = { lat: observation.position.lat, lon: normalizeLon(observation.position.lon) }
    const precision = observation.precisionKm
    return precision !== undefined && Number.isFinite(precision) && precision >= 0
      ? { kind: "point", position, precisionKm: precision }
      : { kind: "point", position }
  }
  if (observation.locator !== undefined) {
    const cell = parseLocator(observation.locator)
    if (cell) return { kind: "area", position: cell.center, bounds: cell.bounds, locator: cell.locator }
  }
  return { kind: "unknown" }
}

/** Parse an observation time. Strings must carry a zone so local time is never assumed. */
export function observationTime(value: MapObservation["observedAt"]): number | undefined {
  if (value instanceof Date) return Number.isFinite(value.getTime()) ? value.getTime() : undefined
  if (typeof value === "number") return Number.isFinite(value) ? value : undefined
  if (!/(Z|[+-]\d{2}:?\d{2})$/i.test(value.trim())) return undefined
  const ms = Date.parse(value)
  return Number.isFinite(ms) ? ms : undefined
}

export interface StationRow {
  /** `layer` and `sourceId`, unique within the list. */
  key: string
  observation: MapObservation
  location: MapLocation
  /** UTC milliseconds, or undefined when the time could not be read. */
  observedAt: number | undefined
  /** Seconds since the observation; negative values are clamped to 0. */
  ageSeconds: number | undefined
  /** False once older than the freshness limit or when the time is unknown. */
  fresh: boolean
  /** Range from home, kilometres, when both ends are known. */
  distanceKm?: number
  longPathKm?: number
  bearing?: number
  longPathBearing?: number
  bearingUndefined?: BearingUndefined
}

export interface StationListOptions {
  /** Operator position; with none, rows carry no range or bearing. */
  home?: LatLon
  /** Current UTC time, milliseconds. Supplied by the caller so tests are fixed. */
  now: number
  /** Age after which a row is stale, seconds. Default 15 minutes. */
  freshSeconds?: number
  /** Layers to leave out. */
  hiddenLayers?: ReadonlySet<string>
}

/**
 * Build list rows: one per layer and source ID, keeping the newest report.
 * Located rows come first, nearest first; unknown locations stay in the
 * list, after them, in label order.
 */
export function buildStationList(observations: Iterable<MapObservation>, options: StationListOptions): StationRow[] {
  const fresh = options.freshSeconds ?? 900
  const newest = new Map<string, { observation: MapObservation; at: number | undefined }>()
  for (const observation of observations) {
    if (options.hiddenLayers?.has(observation.layer)) continue
    const key = `${observation.layer}\u0000${observation.sourceId}`
    const at = observationTime(observation.observedAt)
    const seen = newest.get(key)
    if (!seen || (at !== undefined && (seen.at === undefined || at >= seen.at))) newest.set(key, { observation, at })
  }
  const rows: StationRow[] = []
  for (const [key, { observation, at }] of newest) {
    const location = locate(observation)
    const ageSeconds = at === undefined ? undefined : Math.max(0, (options.now - at) / 1000)
    const row: StationRow = {
      key,
      observation,
      location,
      observedAt: at,
      ageSeconds,
      fresh: ageSeconds !== undefined && ageSeconds <= fresh,
    }
    if (options.home && location.kind !== "unknown") {
      const result = path(options.home, location.position)
      row.distanceKm = result.distanceKm
      row.longPathKm = result.longPathKm
      if (result.bearing !== undefined) row.bearing = result.bearing
      if (result.longPathBearing !== undefined) row.longPathBearing = result.longPathBearing
      if (result.undefinedReason) row.bearingUndefined = result.undefinedReason
    }
    rows.push(row)
  }
  return rows.sort(compareRows)
}

function compareRows(a: StationRow, b: StationRow): number {
  const ak = a.location.kind === "unknown" ? 1 : 0
  const bk = b.location.kind === "unknown" ? 1 : 0
  if (ak !== bk) return ak - bk
  if (a.distanceKm !== undefined && b.distanceKm !== undefined && a.distanceKm !== b.distanceKm) {
    return a.distanceKm - b.distanceKm
  }
  return a.observation.label.localeCompare(b.observation.label) || a.key.localeCompare(b.key)
}

/** "1 234 km" style range, or "—" when unknown. */
export function formatDistance(km: number | undefined, unit: "km" | "mi" = "km"): string {
  if (km === undefined) return "—"
  const value = unit === "mi" ? km / 1.609344 : km
  return `${Math.round(value).toLocaleString("en-US")} ${unit}`
}

/** Three-digit bearing such as "047°", or a word when undefined. */
export function formatBearing(bearing: number | undefined, reason?: BearingUndefined): string {
  if (bearing === undefined) {
    if (reason === "coincident") return "here"
    if (reason === "antipodal") return "any (antipode)"
    if (reason === "origin-at-pole") return "any (pole)"
    return "—"
  }
  const rounded = Math.round(bearing) % 360
  return `${String(rounded).padStart(3, "0")}°`
}

/** Compact age: "40 s", "12 min", "3 h", "2 d". */
export function formatAge(seconds: number | undefined): string {
  if (seconds === undefined) return "unknown age"
  if (seconds < 60) return `${Math.floor(seconds)} s`
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min`
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)} h`
  return `${Math.floor(seconds / 86_400)} d`
}

/** Text a screen reader announces for a row. Colour is never the only cue. */
export function describeRow(row: StationRow): string {
  const o = row.observation
  const parts = [o.label]
  if (o.predicted) parts.push("predicted")
  if (o.estimated && row.location.kind !== "unknown") parts.push("estimated position")
  if (row.location.kind === "unknown") parts.push("location unknown")
  else {
    if (row.location.kind === "area") parts.push(`grid ${row.location.locator}`)
    if (row.distanceKm !== undefined) {
      parts.push(formatDistance(row.distanceKm))
      parts.push(`bearing ${formatBearing(row.bearing, row.bearingUndefined)}`)
    }
  }
  if (o.frequencyHz !== undefined && Number.isFinite(o.frequencyHz)) parts.push(`${(o.frequencyHz / 1e3).toFixed(1)} kHz`)
  parts.push(row.fresh ? formatAge(row.ageSeconds) + " ago" : `stale, ${formatAge(row.ageSeconds)}`)
  parts.push(`layer ${o.layer}`)
  if (o.source) parts.push(`from ${o.source}`)
  return parts.join(", ")
}

export type ListKey = "ArrowDown" | "ArrowUp" | "Home" | "End" | "PageDown" | "PageUp"

/**
 * Next active index for a list key. `-1` means nothing is active yet; the
 * first ArrowDown or Home lands on the first row. Returns `undefined` for
 * keys the list does not handle so the caller lets them through.
 */
export function nextIndex(current: number, key: string, count: number, page = 10): number | undefined {
  if (count <= 0) return undefined
  const last = count - 1
  switch (key) {
    case "ArrowDown":
      return current < 0 ? 0 : Math.min(last, current + 1)
    case "ArrowUp":
      return current < 0 ? last : Math.max(0, current - 1)
    case "Home":
      return 0
    case "End":
      return last
    case "PageDown":
      return Math.min(last, Math.max(0, current) + page)
    case "PageUp":
      return Math.max(0, (current < 0 ? last : current) - page)
    default:
      return undefined
  }
}
