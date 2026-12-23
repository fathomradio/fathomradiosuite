/**
 * Map navigation state: zoom and pan over projected coordinates, keyboard
 * moves, and up to six saved views. Pure functions with no DOM.
 */

import { isValidPosition, type LatLon } from "./geo.ts"
import { project, type Point, type Projection } from "./projection.ts"

export const MIN_ZOOM = 1
/** About 80 km across, for local packet stations. */
export const MAX_ZOOM = 512
export const MAX_SAVED_VIEWS = 6

export interface ViewState {
  /** Projected point at the middle of the view. */
  center: Point
  /** 1 shows the whole map. */
  zoom: number
}

export const WHOLE_MAP: ViewState = { center: { x: 0, y: 0 }, zoom: 1 }

function clamp(v: number, lo: number, hi: number): number {
  // Adding 0 turns −0 into 0 so equal views compare equal.
  return Math.min(hi, Math.max(lo, v)) + 0
}

/** Keep the view inside the map: the visible half-width is 1 / zoom. */
export function clampView(view: ViewState): ViewState {
  const zoom = clamp(Number.isFinite(view.zoom) ? view.zoom : 1, MIN_ZOOM, MAX_ZOOM)
  const limit = 1 - 1 / zoom
  return {
    zoom,
    center: {
      x: clamp(Number.isFinite(view.center.x) ? view.center.x : 0, -limit, limit),
      y: clamp(Number.isFinite(view.center.y) ? view.center.y : 0, -limit, limit),
    },
  }
}

/**
 * The closest view that holds all of `positions` with some room around them,
 * not closer than `maxZoom`. Nothing when none of them is on the map. On a
 * Mercator map, positions on both sides of the date line give a wide view.
 */
export function fitView(projection: Projection, positions: readonly LatLon[], maxZoom = MAX_ZOOM): ViewState | undefined {
  const points = positions.filter(isValidPosition).map((p) => project(projection, p)).filter((p) => p !== undefined)
  if (!points.length) return undefined
  let [left, right, low, high] = [Infinity, -Infinity, Infinity, -Infinity]
  for (const { x, y } of points) {
    left = Math.min(left, x)
    right = Math.max(right, x)
    low = Math.min(low, y)
    high = Math.max(high, y)
  }
  // The whole map is 2 wide.
  const zoom = Math.min(maxZoom, 1.6 / Math.max(right - left, high - low, 1e-6))
  return clampView({ center: { x: (left + right) / 2, y: (low + high) / 2 }, zoom })
}

/** Zoom by `factor`, keeping `anchor` (a projected point) under the same screen position. */
export function zoomAt(view: ViewState, factor: number, anchor: Point = view.center): ViewState {
  const zoom = clamp(view.zoom * factor, MIN_ZOOM, MAX_ZOOM)
  const k = view.zoom / zoom
  return clampView({
    zoom,
    center: {
      x: anchor.x + (view.center.x - anchor.x) * k,
      y: anchor.y + (view.center.y - anchor.y) * k,
    },
  })
}

/** Pan by a fraction of the visible width and height. */
export function panBy(view: ViewState, dx: number, dy: number): ViewState {
  return clampView({
    zoom: view.zoom,
    center: { x: view.center.x + (dx * 2) / view.zoom, y: view.center.y + (dy * 2) / view.zoom },
  })
}

/** Projected point under a fraction (0 to 1) of the view's width and height. */
export function viewToMap(view: ViewState, fx: number, fy: number): Point {
  return {
    x: view.center.x + (fx * 2 - 1) / view.zoom,
    y: view.center.y + (fy * 2 - 1) / view.zoom,
  }
}

/** SVG viewBox for the view, with projected units scaled by `scale`. */
/**
 * A drag or pinch. `from` and `to` are the pointers' positions as fractions
 * of the map's box (0 to 1 across and down) when the gesture started and
 * now; `start` is the view when it started. One pointer keeps the map point
 * under it under it. Two pointers zoom by the change in their spacing and
 * keep the map point under their midpoint under the midpoint. Anything else
 * leaves the view alone.
 */
export function gestureView(start: ViewState, from: readonly Point[], to: readonly Point[]): ViewState {
  if (from.length !== to.length || from.length < 1 || from.length > 2) return start
  const mid = (ps: readonly Point[]) => ({
    x: ps.reduce((a, p) => a + p.x, 0) / ps.length,
    y: ps.reduce((a, p) => a + p.y, 0) / ps.length,
  })
  const spread = (ps: readonly Point[]) => (ps.length === 2 ? Math.hypot(ps[0].x - ps[1].x, ps[0].y - ps[1].y) : 0)
  const m0 = mid(from)
  const m1 = mid(to)
  const d0 = spread(from)
  const d1 = spread(to)
  const factor = d0 > 1e-3 && d1 > 1e-3 ? d1 / d0 : 1
  const zoom = clamp(start.zoom * factor, MIN_ZOOM, MAX_ZOOM)
  const held = viewToMap(start, m0.x, m0.y)
  return clampView({
    zoom,
    center: { x: held.x - (m1.x * 2 - 1) / zoom, y: held.y - (m1.y * 2 - 1) / zoom },
  })
}

export function viewBox(view: ViewState, scale: number): string {
  const half = scale / view.zoom
  const f = (v: number) => Number(v.toFixed(3))
  return `${f(view.center.x * scale - half)} ${f(view.center.y * scale - half)} ${f(2 * half)} ${f(2 * half)}`
}

/**
 * The move for a key, or `undefined` when the key is not a map key:
 * arrows pan by a fifth, + and − zoom by two, 0 shows the whole map.
 */
export function keyMove(view: ViewState, key: string): ViewState | undefined {
  switch (key) {
    case "ArrowLeft":
      return panBy(view, -0.2, 0)
    case "ArrowRight":
      return panBy(view, 0.2, 0)
    case "ArrowUp":
      return panBy(view, 0, -0.2)
    case "ArrowDown":
      return panBy(view, 0, 0.2)
    case "+":
    case "=":
      return zoomAt(view, 2)
    case "-":
    case "_":
      return zoomAt(view, 0.5)
    case "0":
      return WHOLE_MAP
    default:
      return undefined
  }
}

/** A saved view: projection plus zoom and centre. */
export interface SavedView {
  name: string
  projection: Projection
  view: ViewState
}

/** Store `saved` in slot `index` (0 to 5), returning a new list of six slots. */
export function saveView(
  slots: readonly (SavedView | undefined)[],
  index: number,
  saved: SavedView,
): (SavedView | undefined)[] {
  if (!Number.isInteger(index) || index < 0 || index >= MAX_SAVED_VIEWS) throw new RangeError("slot must be 0 to 5")
  const out = Array.from({ length: MAX_SAVED_VIEWS }, (_, i) => slots[i])
  out[index] = { name: saved.name.trim() || `View ${index + 1}`, projection: saved.projection, view: clampView(saved.view) }
  return out
}

function readProjection(value: unknown): Projection | undefined {
  if (typeof value !== "object" || value === null) return undefined
  const p = value as { kind?: unknown; centerLon?: unknown; home?: unknown }
  if (p.kind === "mercator") {
    if (p.centerLon === undefined) return { kind: "mercator" }
    return typeof p.centerLon === "number" && Math.abs(p.centerLon) <= 180
      ? { kind: "mercator", centerLon: p.centerLon }
      : undefined
  }
  if (p.kind === "azimuthal" && isValidPosition(p.home as Partial<LatLon>)) {
    const home = p.home as LatLon
    return { kind: "azimuthal", home: { lat: home.lat, lon: home.lon } }
  }
  return undefined
}

/**
 * Read saved views from stored JSON. Anything unreadable becomes an empty
 * slot rather than an error, so a damaged setting never blocks the map.
 */
export function parseSavedViews(json: string): (SavedView | undefined)[] {
  let data: unknown
  try {
    data = JSON.parse(json)
  } catch {
    data = undefined
  }
  const list = Array.isArray(data) ? data : []
  return Array.from({ length: MAX_SAVED_VIEWS }, (_, i) => {
    const item = list[i] as { name?: unknown; projection?: unknown; view?: unknown } | null | undefined
    if (!item || typeof item !== "object") return undefined
    const projection = readProjection(item.projection)
    const v = item.view as { center?: { x?: unknown; y?: unknown }; zoom?: unknown } | undefined
    if (!projection || !v || typeof v.zoom !== "number" || typeof v.center?.x !== "number" || typeof v.center?.y !== "number") {
      return undefined
    }
    return {
      name: typeof item.name === "string" && item.name.trim() ? item.name.trim() : `View ${i + 1}`,
      projection,
      view: clampView({ zoom: v.zoom, center: { x: v.center.x, y: v.center.y } }),
    }
  })
}
