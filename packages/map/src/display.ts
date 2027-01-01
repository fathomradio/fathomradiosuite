/**
 * What the map draws besides stations, and how: line styles, range rings,
 * night shading, grid labels, the sun and moon, and cell colours. Plain data
 * that an app can store. Pure functions with no DOM.
 */

import { CELL_COLORS, type CellMode, type CellPrecision, type CellStyle } from "./cells.ts"
import { isValidPosition, toLocator, type LatLon } from "./geo.ts"
import { BANDS, DEFAULT_PINS, type BandName, type ModeKind, type PinColoring, type PinDisplay } from "./pins.ts"
import { project, TWILIGHT, unproject, type Point, type Projection } from "./projection.ts"
import type { ViewState } from "./view.ts"

/** The kinds of line that are styled each on their own. */
export const LINE_LABELS = {
  coast: "Coastlines",
  countries: "Country borders",
  states: "State and province borders",
  zones: "Time zone borders",
  meridians: "Meridians and parallels",
  parallels: "Equator, tropics and polar circles",
  grid: "Grid squares",
  rings: "Range rings from home",
  path: "Path to the selected station",
  own: "Stations calling you",
  others: "Stations calling each other",
  heard: "Stations heard here",
} as const
export type LineKind = keyof typeof LINE_LABELS

export interface LineStyle {
  on: boolean
  /** CSS colour. */
  color: string
  /** 0 to 1. */
  opacity: number
  /** Screen pixels. */
  width: number
  /** Only for paths between stations. */
  dash?: LineDash
  /** Dashes run from the station that sends, unless the system asks for less motion. */
  moving?: boolean
}

export const DASH_LABELS = { solid: "Solid", dashed: "Dashed", dotted: "Dotted" } as const
export type LineDash = keyof typeof DASH_LABELS

/** 1 starts the shading at the horizon, 2 at the end of civil twilight, 3 of nautical and 4 of astronomical. */
export type NightFrom = 1 | 2 | 3 | 4
export const NIGHT_LABELS: Record<NightFrom, string> = {
  1: "Horizon",
  2: "Civil twilight, 6° below",
  3: "Nautical twilight, 12° below",
  4: "Astronomical twilight, 18° below",
}

export interface MapDisplay {
  lines: Record<LineKind, LineStyle>
  /** Degrees between meridians and between parallels. */
  spacingDeg: number
  /** Kilometres between range rings. */
  ringsKm: number
  /** Write the locator in each grid square that is large enough. */
  gridLabels: boolean
  night: { on: boolean; from: NightFrom; opacity: number }
  sun: boolean
  moon: boolean
  cells: {
    on: boolean
    mode: CellMode
    precision: CellPrecision
    /** Live traffic drops out after this many minutes. */
    minutes: number
    fillOpacity: number
    colors: CellStyle["colors"]
  }
  pins: PinDisplay
}

export const SPACINGS_DEG = [10, 15, 30, 45] as const
export const RINGS_KM = [500, 1000, 2000, 2500, 5000] as const

export const DEFAULT_DISPLAY: MapDisplay = {
  lines: {
    coast: { on: true, color: "currentColor", opacity: 0.8, width: 1 },
    countries: { on: false, color: "currentColor", opacity: 0.5, width: 0.8 },
    states: { on: false, color: "currentColor", opacity: 0.4, width: 0.6 },
    zones: { on: false, color: "var(--color-amber)", opacity: 0.7, width: 1 },
    meridians: { on: true, color: "var(--color-line)", opacity: 1, width: 0.6 },
    parallels: { on: false, color: "var(--color-line)", opacity: 1, width: 1 },
    grid: { on: true, color: "var(--color-muted)", opacity: 0.6, width: 0.8 },
    rings: { on: false, color: "var(--color-amber)", opacity: 1, width: 0.8 },
    path: { on: true, color: "var(--color-amber)", opacity: 1, width: 2 },
    own: { on: true, color: "var(--color-foam)", opacity: 1, width: 2, dash: "solid", moving: false },
    others: { on: false, color: "var(--color-ink)", opacity: 0.8, width: 1.4, dash: "dashed", moving: false },
    heard: { on: false, color: "var(--color-ink)", opacity: 0.6, width: 1.4, dash: "dotted", moving: false },
  },
  spacingDeg: 30,
  ringsKm: 2500,
  gridLabels: false,
  night: { on: true, from: 1, opacity: 0.48 },
  sun: false,
  moon: false,
  cells: { on: false, mode: "combined", precision: 4, minutes: 15, fillOpacity: 0.35, colors: CELL_COLORS },
  pins: DEFAULT_PINS,
}

type Loose = Record<string, unknown>
const object = (v: unknown): Loose => (typeof v === "object" && v !== null ? (v as Loose) : {})
const flag = (v: unknown, usual: boolean) => (typeof v === "boolean" ? v : usual)
const oneOf = <T>(v: unknown, all: readonly T[], usual: T): T => (all.includes(v as T) ? (v as T) : usual)
const within = (v: unknown, lo: number, hi: number, usual: number) =>
  typeof v === "number" && Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : usual
/** Only `#rrggbb` is taken from storage. Everything else is the usual colour. */
const color = (v: unknown, usual: string) => (typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v) ? v : usual)

/** Read stored display settings. Each unreadable value becomes the usual one. */
export function parseDisplay(json: string | null | undefined): MapDisplay {
  let data: Loose = {}
  try {
    data = object(JSON.parse(json ?? ""))
  } catch {
    // Nothing stored, or damaged.
  }
  const usual = DEFAULT_DISPLAY
  const lines = object(data.lines)
  const night = object(data.night)
  const cells = object(data.cells)
  const colors = object(cells.colors)
  const pins = object(data.pins)
  const bands = object(pins.bands)
  const modes = object(pins.modes)
  return {
    lines: Object.fromEntries(
      (Object.keys(LINE_LABELS) as LineKind[]).map((kind) => {
        const l = object(lines[kind])
        const u = usual.lines[kind]
        return [kind, { on: flag(l.on, u.on), color: color(l.color, u.color), opacity: within(l.opacity, 0, 1, u.opacity), width: within(l.width, 0.2, 5, u.width), ...(u.dash && { dash: oneOf(l.dash, Object.keys(DASH_LABELS) as LineDash[], u.dash), moving: flag(l.moving, false) }) }]
      }),
    ) as Record<LineKind, LineStyle>,
    spacingDeg: oneOf<number>(data.spacingDeg, SPACINGS_DEG, usual.spacingDeg),
    ringsKm: oneOf<number>(data.ringsKm, RINGS_KM, usual.ringsKm),
    gridLabels: flag(data.gridLabels, usual.gridLabels),
    night: { on: flag(night.on, usual.night.on), from: oneOf<NightFrom>(night.from, [1, 2, 3, 4], usual.night.from), opacity: within(night.opacity, 0, 1, usual.night.opacity) },
    sun: flag(data.sun, usual.sun),
    moon: flag(data.moon, usual.moon),
    cells: {
      on: flag(cells.on, usual.cells.on),
      mode: oneOf<CellMode>(cells.mode, ["log", "live", "combined"], usual.cells.mode),
      precision: oneOf<CellPrecision>(cells.precision, [2, 4, 6], usual.cells.precision),
      minutes: within(cells.minutes, 1, 1440, usual.cells.minutes),
      fillOpacity: within(cells.fillOpacity, 0, 1, usual.cells.fillOpacity),
      colors: Object.fromEntries(
        Object.entries(usual.cells.colors).map(([kind, u]) => [kind, color(colors[kind], u)]),
      ) as CellStyle["colors"],
    },
    pins: {
      color: oneOf<PinColoring>(pins.color, ["layer", "band", "mode"], usual.pins.color),
      squares: flag(pins.squares, usual.pins.squares),
      bands: Object.fromEntries(BANDS.map(([name, , , u]) => [name, color(bands[name], u)])) as Record<BandName, string>,
      modes: Object.fromEntries(Object.entries(usual.pins.modes).map(([kind, u]) => [kind, color(modes[kind], u)])) as Record<ModeKind, string>,
      layers: Object.fromEntries(Object.entries(object(pins.layers)).filter(([, v]) => color(v, "") !== "").slice(0, 50)) as Record<string, string>,
    },
  }
}

/** Distances of the rings around home, up to half way round the earth. */
export function ringDistances(everyKm: number): number[] {
  if (!(everyKm >= 100)) return []
  return Array.from({ length: Math.floor(20_000 / everyKm) }, (_, i) => (i + 1) * everyKm)
}

/**
 * The layers of night shading: where each starts, in degrees of sun elevation,
 * and how strongly to draw it. Each lies on the ones before it, and together
 * they reach the chosen opacity where the night is darkest.
 */
export function nightLayers(night: MapDisplay["night"]): { below: number; opacity: number }[] {
  if (!night.on || night.opacity <= 0) return []
  const levels = TWILIGHT.filter((t) => t.level >= night.from)
  let light = 1
  return levels.map(({ below }, i) => {
    const target = 1 - (night.opacity * (i + 1)) / levels.length
    const opacity = light > 0 ? 1 - target / light : 1
    light = target
    return { below, opacity }
  })
}

export interface GridLabel {
  locator: string
  at: Point
}

/** Zoom from which squares such as `FN31` are drawn and named. Below it, fields such as `FN`. */
export const SQUARES_ZOOM = 8

/**
 * Names for the grid squares in view, at the middle of each, in projected
 * coordinates. Fields when zoomed out, squares when close.
 */
export function gridLabels(projection: Projection, view: ViewState): GridLabel[] {
  const reach = 1 / view.zoom
  const seen = (p: Point | undefined, extra = 0): p is Point =>
    p !== undefined && Math.abs(p.x - view.center.x) <= reach + extra && Math.abs(p.y - view.center.y) <= reach + extra
  const out: GridLabel[] = []
  const put = (center: LatLon, pairs: 1 | 2) => {
    const at = project(projection, center)
    if (seen(at)) out.push({ locator: toLocator(center, pairs), at })
  }
  if (view.zoom < SQUARES_ZOOM) {
    for (let lat = -85; lat < 90; lat += 10) for (let lon = -170; lon < 180; lon += 20) put({ lat, lon }, 1)
    return out
  }
  const box = viewBounds(projection, view)
  if (!box) return out
  for (let lat = Math.floor(box.south) + 0.5; lat < box.north; lat++) {
    for (let lon = Math.floor(box.west / 2) * 2 + 1; lon < box.east; lon += 2) {
      if (out.length >= 600) return out
      const center = { lat, lon: ((lon + 540) % 360) - 180 }
      if (isValidPosition(center)) put(center, 2)
    }
  }
  return out
}

/**
 * The part of the world in view as a box of whole degrees. `east` passes 180
 * when the view crosses the date line. Nothing when the view holds no map.
 * A view over a pole takes every longitude.
 */
export function viewBounds(projection: Projection, view: ViewState): { south: number; west: number; north: number; east: number } | undefined {
  const reach = 1 / view.zoom
  const points: LatLon[] = []
  for (let i = -4; i <= 4; i++) {
    for (let j = -4; j <= 4; j++) {
      const p = unproject(projection, { x: view.center.x + (i * reach) / 4, y: view.center.y + (j * reach) / 4 })
      if (p) points.push(p)
    }
  }
  if (!points.length) return undefined
  const middle = unproject(projection, view.center) ?? points[0]!
  let [south, north, west, east] = [90, -90, 180, -180]
  for (const p of points) {
    south = Math.min(south, p.lat)
    north = Math.max(north, p.lat)
    const off = ((p.lon - middle.lon + 540) % 360) - 180
    west = Math.min(west, off)
    east = Math.max(east, off)
  }
  const inView = (lat: number) => {
    const pole = project(projection, { lat, lon: 0 })
    return pole !== undefined && Math.abs(pole.x - view.center.x) <= reach && Math.abs(pole.y - view.center.y) <= reach
  }
  // On a Mercator map a pole is a whole edge, not a point.
  const poles = projection.kind === "azimuthal" ? [inView(-90), inView(90)] : [false, false]
  const round = poles[0] || poles[1]
  return {
    south: poles[0] ? -90 : Math.max(-90, Math.floor(south)),
    north: poles[1] ? 90 : Math.min(90, Math.ceil(north)),
    west: round ? -180 : Math.floor(middle.lon + west),
    east: round ? 180 : Math.ceil(middle.lon + east),
  }
}
