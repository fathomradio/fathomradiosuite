/**
 * Opt-in map overlays. Each overlay is a layer of `MapObservation`s fed by a
 * suite app over the station bus, or by an offline data set the operator
 * installs. Every overlay starts hidden. Pure functions with no DOM.
 */

import { isValidPosition, normalizeLon, type LatLon } from "./geo.ts"
import { rangeRings, type Point } from "./projection.ts"
import type { MapObservation } from "./stations.ts"

export interface OverlayDefinition {
  /** Layer name carried by observations. */
  id: string
  label: string
  /** Where the data comes from, shown next to the toggle. */
  source: string
  /** CSS colour for pins and cells. */
  color: string
  /** Default age limit, minutes. `undefined` keeps every age. */
  maxAgeMinutes?: number
  /**
   * Set when the overlay needs an offline data set that is not bundled.
   * The panel shows this instead of drawing nothing silently.
   */
  needsData?: string
}

/** The suite's overlays, in drawing order (later draws on top). */
export const OVERLAYS: readonly OverlayDefinition[] = [
  {
    id: "worked",
    label: "Worked",
    source: "Logger contacts (qso_logged)",
    color: "var(--color-muted)",
  },
  {
    id: "spots",
    label: "DX spots",
    source: "CW and Digital spots",
    color: "var(--color-amber)",
    maxAgeMinutes: 30,
  },
  {
    id: "aprs",
    label: "APRS",
    source: "Digital packet receive",
    color: "var(--color-foam)",
    maxAgeMinutes: 60,
  },
  {
    id: "satellite",
    label: "Satellite passes",
    source: "Satellite predictions",
    color: "var(--color-foam)",
  },
  {
    id: "sdr",
    label: "SDR observations",
    source: "SDR receivers",
    color: "var(--color-amber)",
    maxAgeMinutes: 30,
  },
  {
    id: "pota",
    label: "Parks (POTA)",
    source: "Offline park list",
    color: "var(--color-foam)",
    needsData: "Install a park list with a documented license to show parks.",
  },
  {
    id: "sota",
    label: "Summits (SOTA)",
    source: "Offline summit list",
    color: "var(--color-foam)",
    needsData: "Install a summit list with a documented license to show summits.",
  },
]

const BY_ID = new Map(OVERLAYS.map((o) => [o.id, o]))

export function overlay(id: string): OverlayDefinition | undefined {
  return BY_ID.get(id)
}

export interface OverlaySetting {
  visible: boolean
  /** Age limit, minutes. `undefined` keeps every age. */
  maxAgeMinutes?: number
  /** Most items drawn for the layer, newest first. */
  maxCount?: number
}

export type OverlaySettings = Readonly<Record<string, OverlaySetting>>

/** Every overlay hidden, with its default age limit. */
export function defaultOverlaySettings(): Record<string, OverlaySetting> {
  return Object.fromEntries(OVERLAYS.map((o) => [o.id, { visible: false, maxAgeMinutes: o.maxAgeMinutes }]))
}

function positive(v: unknown): number | undefined {
  return typeof v === "number" && Number.isFinite(v) && v > 0 ? v : undefined
}

/**
 * Read stored settings. Unknown layers and unreadable values fall back to
 * the defaults, so a damaged setting never shows a layer the operator did
 * not turn on.
 */
export function parseOverlaySettings(json: string): Record<string, OverlaySetting> {
  const out = defaultOverlaySettings()
  let data: unknown
  try {
    data = JSON.parse(json)
  } catch {
    return out
  }
  if (typeof data !== "object" || data === null) return out
  for (const [id, value] of Object.entries(data as Record<string, unknown>)) {
    if (!(id in out) || typeof value !== "object" || value === null) continue
    const v = value as { visible?: unknown; maxAgeMinutes?: unknown; maxCount?: unknown }
    out[id] = {
      visible: v.visible === true,
      maxAgeMinutes: v.maxAgeMinutes === null ? undefined : (positive(v.maxAgeMinutes) ?? out[id].maxAgeMinutes),
      maxCount: positive(v.maxCount),
    }
  }
  return out
}

function timeOf(o: MapObservation): number | undefined {
  const v = o.observedAt
  const ms = v instanceof Date ? v.getTime() : typeof v === "number" ? v : undefined
  if (ms !== undefined) return Number.isFinite(ms) ? ms : undefined
  if (typeof v === "string" && /(Z|[+-]\d\d:?\d\d)$/.test(v)) {
    const parsed = Date.parse(v)
    return Number.isFinite(parsed) ? parsed : undefined
  }
  return undefined
}

/**
 * Observations to draw: only visible layers, inside each layer's age limit,
 * at most `maxCount` per layer keeping the newest. Items with an unreadable
 * time are kept (they show as stale) unless the layer has an age limit,
 * because their age cannot be shown to be inside it.
 */
export function applyOverlays(
  observations: Iterable<MapObservation>,
  settings: OverlaySettings,
  now: number,
): MapObservation[] {
  const byLayer = new Map<string, { o: MapObservation; t: number | undefined }[]>()
  for (const o of observations) {
    const setting = settings[o.layer]
    if (!setting?.visible) continue
    const t = timeOf(o)
    if (setting.maxAgeMinutes !== undefined && (t === undefined || now - t > setting.maxAgeMinutes * 60_000)) continue
    const list = byLayer.get(o.layer) ?? []
    list.push({ o, t })
    byLayer.set(o.layer, list)
  }
  const out: MapObservation[] = []
  for (const [layer, list] of byLayer) {
    const max = settings[layer]?.maxCount
    list.sort((a, b) => (b.t ?? -Infinity) - (a.t ?? -Infinity))
    for (const { o } of max === undefined ? list : list.slice(0, max)) out.push(o)
  }
  return out
}

/** A `spot`, `qso_logged` (station API 1.0–1.2) or `map_observation` (1.3, shapes 1.5) event. */
export type StationEvent =
  | { type: "spot"; spot: StationNotice & { snr?: number; comment?: string; peer?: string } }
  | { type: "qso_logged"; qso: StationNotice & { time_on?: string } }
  | { type: "map_observation"; observation: MapNoticeJson }
  | { type: string }

/** The `observation` of a `map_observation` event. `path` and `footprint_km` are 1.5. */
export interface MapNoticeJson {
  event_id: string
  layer: string
  label: string
  source: string
  utc_ms?: number
  lat?: number
  lon?: number
  precision_km?: number
  locator?: string
  freq_hz?: number
  predicted?: boolean
  /** `[lat, lon]` pairs in order. */
  path?: [number, number][]
  footprint_km?: number
}

interface StationNotice {
  call: string
  freq_hz?: number
  mode?: string
  grid?: string
  event_id?: string
  utc_ms?: number | null
}

/** `YYYYMMDD HHMMSS` UTC, as `qso_logged` carries it. */
function parseTimeOn(text: string | undefined): number | undefined {
  const m = /^(\d{4})(\d{2})(\d{2}) (\d{2})(\d{2})(\d{2})$/.exec(text ?? "")
  if (!m) return undefined
  const [y, mo, d, h, mi, s] = m.slice(1).map(Number)
  const ms = Date.UTC(y, mo - 1, d, h, mi, s)
  const back = new Date(ms)
  return back.getUTCMonth() === mo - 1 && back.getUTCDate() === d && h < 24 && mi < 60 && s < 60 ? ms : undefined
}

/**
 * Turn a station event into a map observation. The grid is the only
 * location used: a callsign never locates a station. Events from 1.0 and
 * 1.1 peers have no `event_id`, so one is derived from the call, frequency
 * and time; an event with no time at all gets `NaN` and shows as stale.
 */
export function observationFromEvent(event: StationEvent): MapObservation | undefined {
  if (event.type === "spot" && "spot" in event) {
    const s = event.spot
    const t = typeof s.utc_ms === "number" ? s.utc_ms : Number.NaN
    return {
      sourceId: s.event_id || `spot:${s.peer ?? ""}:${s.call}:${s.freq_hz ?? 0}:${Number.isFinite(t) ? t : ""}`,
      observedAt: t,
      layer: "spots",
      label: s.call,
      locator: s.grid || undefined,
      frequencyHz: s.freq_hz || undefined,
    }
  }
  if (event.type === "map_observation" && "observation" in event) {
    const m = event.observation
    if (!m.event_id || !m.layer || !m.label) return undefined
    const hasPosition = typeof m.lat === "number" && typeof m.lon === "number"
    return {
      sourceId: m.event_id,
      observedAt: typeof m.utc_ms === "number" ? m.utc_ms : Number.NaN,
      layer: m.layer,
      label: m.label,
      ...(hasPosition ? { position: { lat: m.lat as number, lon: m.lon as number } } : {}),
      ...(typeof m.precision_km === "number" ? { precisionKm: m.precision_km } : {}),
      locator: m.locator || undefined,
      frequencyHz: m.freq_hz || undefined,
      ...(m.predicted ? { predicted: true } : {}),
      ...(Array.isArray(m.path) && m.path.length > 0
        ? { path: m.path.filter((p) => Array.isArray(p) && p.length === 2).map(([lat, lon]) => ({ lat, lon })) }
        : {}),
      ...(typeof m.footprint_km === "number" ? { footprintKm: m.footprint_km } : {}),
      source: m.source,
    }
  }
  if (event.type === "qso_logged" && "qso" in event) {
    const q = event.qso
    const t = typeof q.utc_ms === "number" ? q.utc_ms : (parseTimeOn(q.time_on) ?? Number.NaN)
    return {
      sourceId: q.event_id || `qso:${q.call}:${q.freq_hz ?? 0}:${q.time_on ?? ""}`,
      observedAt: t,
      layer: "worked",
      label: q.call,
      locator: q.grid || undefined,
      frequencyHz: q.freq_hz || undefined,
    }
  }
  return undefined
}

/**
 * The lines to draw for an observation besides its marker: the valid points
 * of its path, and the footprint circle when it has a position and a radius
 * between zero and half the earth's circumference. The view splits both
 * where they cross the edge of the map.
 */
export function observationShapes(o: Pick<MapObservation, "position" | "path" | "footprintKm">): {
  path: LatLon[]
  footprint: LatLon[] | undefined
} {
  const path = (o.path ?? []).filter((p) => isValidPosition(p)).map((p) => ({ lat: p.lat, lon: normalizeLon(p.lon) }))
  const km = o.footprintKm
  const footprint =
    isValidPosition(o.position) && typeof km === "number" && Number.isFinite(km) && km > 0
      ? rangeRings(o.position, [km])[0]
      : undefined
  return { path, footprint: footprint && [...footprint, footprint[0]] }
}

/** `stroke-dasharray` for an item's line, or for its coverage circle. */
export function dashes(o: Pick<MapObservation, "predicted" | "style">, circle = false): string | undefined {
  const dash = o.style?.dash ?? (circle ? "dotted" : o.predicted ? "dashed" : "solid")
  return { solid: undefined, dashed: "4 3", dotted: "1 3" }[dash]
}

/**
 * An arrowhead of length `size` at the end of a projected line, as three
 * points. Nothing when the line has no direction.
 */
export function arrowHead(line: readonly Point[], size: number): Point[] | undefined {
  const tip = line.at(-1)
  const from = tip && line.filter((p) => Math.hypot(tip.x - p.x, tip.y - p.y) > 1e-9).at(-1)
  if (!tip || !from) return undefined
  const length = Math.hypot(tip.x - from.x, tip.y - from.y)
  const x = ((tip.x - from.x) / length) * size
  const y = ((tip.y - from.y) / length) * size
  return [
    { x: tip.x - x - y / 2, y: tip.y - y + x / 2 },
    tip,
    { x: tip.x - x + y / 2, y: tip.y - y - x / 2 },
  ]
}
