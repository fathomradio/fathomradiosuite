/**
 * What lies behind the map without the internet: the height of the land and
 * the depth of the sea in several styles, and a picture from space. The
 * pictures are read once, when one is first shown.
 */

import { isDaylight, type LatLon } from "./geo.ts"
import { unproject, type Projection } from "./projection.ts"
import type { ViewState } from "./view.ts"

export const RELIEF_ATTRIBUTION = "Relief: NOAA ETOPO 2022"
export const EARTH_ATTRIBUTION = "Picture: NASA Earth Observatory"

type Rgb = readonly [number, number, number]
/** Colors by height in meters, from the deepest. Between two of them they run over, except at the coast. */
type Stops = readonly (readonly [meters: number, color: string])[]
interface Look {
  name: string
  sea?: Stops
  land?: Stops
  /** How strongly the light falls, 0 to 1. */
  light: number
  /** For a picture from space: how much of its light and of its color is kept. */
  dim?: number
  color?: number
}

export const RELIEF_STYLES = {
  atlas: { name: "Atlas", light: 0.7, sea: [[-9000, "#1b4f86"], [-5000, "#3a7cb5"], [-3000, "#5b9bcb"], [-200, "#a6d0e8"], [0, "#c6e4f2"]], land: [[0, "#7fb56c"], [200, "#a9c97d"], [600, "#e5dca0"], [1500, "#d1a96b"], [3000, "#a5714a"], [4500, "#d9cfc8"], [6000, "#ffffff"]] },
  pale: { name: "Pale relief", light: 0.5, sea: [[-9000, "#bccdd8"], [0, "#dfe9ee"]], land: [[0, "#f1f2ea"], [1500, "#eae3d5"], [4500, "#f8f7f4"]] },
  ocean: { name: "Sea floor", light: 0.9, sea: [[-9000, "#08183f"], [-6000, "#123b7a"], [-4000, "#1f64a8"], [-2500, "#3d93c7"], [-200, "#8fd0dc"], [0, "#c9eef0"]], land: [[0, "#6d6a63"], [6000, "#8b877e"]] },
  land: { name: "Mountains", light: 1, sea: [[-9000, "#c4d6e0"], [0, "#c4d6e0"]], land: [[0, "#dfe5cf"], [400, "#cfd0a6"], [1200, "#c2a878"], [2500, "#9d7853"], [4500, "#cdbfb4"], [6000, "#ffffff"]] },
  contrast: { name: "High contrast", light: 0.3, sea: [[-9000, "#2f7fc0"], [0, "#5aa9dd"]], land: [[0, "#ffffff"], [3000, "#d8d8d8"]] },
  gray: { name: "Gray relief", light: 0.8, sea: [[-9000, "#8a8a8a"], [0, "#b2b2b2"]], land: [[0, "#d9d9d9"], [5000, "#f5f5f5"]] },
  dark: { name: "Dark relief", light: 0.7, sea: [[-9000, "#050a10"], [0, "#122030"]], land: [[0, "#232a2b"], [1500, "#33352f"], [5000, "#5a5750"]] },
  midnight: { name: "Midnight", light: 0.7, sea: [[-9000, "#02040f"], [0, "#0b1838"]], land: [[0, "#1c2f5c"], [2000, "#2c4479"], [5000, "#5573ab"]] },
  red: { name: "Night red", light: 0.6, sea: [[-9000, "#050101"], [0, "#0d0303"]], land: [[0, "#1f0909"], [2000, "#331010"], [5000, "#4d1a1a"]] },
  earth: { name: "From space", light: 0, dim: 1, color: 1 },
  earthDark: { name: "From space, dark", light: 0, dim: 0.45, color: 0.6 },
} as const satisfies Record<string, Look>
export type ReliefStyle = keyof typeof RELIEF_STYLES

/** Of which pictures a style is made. */
export const isFromSpace = (style: ReliefStyle) => "dim" in RELIEF_STYLES[style]

/** What the operator chose to see behind the map. An app stores it. */
export interface ReliefChoice {
  on: boolean
  style: ReliefStyle
  /** Take `nightStyle` while the sun is down at home. */
  atNight: boolean
  nightStyle: ReliefStyle
  /** 0.3 to 1.5. 1 is the usual. */
  brightness: number
}
export const DEFAULT_RELIEF: ReliefChoice = { on: false, style: "atlas", atNight: false, nightStyle: "dark", brightness: 1 }

/** Read a stored choice. Each unreadable part becomes the usual one, which is off. */
export function parseRelief(json: string | null | undefined): ReliefChoice {
  let v: Record<string, unknown> = {}
  try {
    const data: unknown = JSON.parse(json ?? "")
    if (typeof data === "object" && data !== null) v = data as Record<string, unknown>
  } catch {
    // Nothing stored, or damaged.
  }
  const usual = DEFAULT_RELIEF
  const style = (of: unknown, or: ReliefStyle) => (typeof of === "string" && Object.hasOwn(RELIEF_STYLES, of) ? (of as ReliefStyle) : or)
  const brightness = typeof v.brightness === "number" && Number.isFinite(v.brightness) ? Math.min(1.5, Math.max(0.3, v.brightness)) : usual.brightness
  return { on: v.on === true, style: style(v.style, usual.style), atNight: v.atNight === true, nightStyle: style(v.nightStyle, usual.nightStyle), brightness }
}

/** The style for now. Without a home there is no night. */
export const reliefNow = (choice: ReliefChoice, home: LatLon | undefined, now: Date): ReliefStyle =>
  choice.atNight && home && !isDaylight(home, now) ? choice.nightStyle : choice.style

/** A picture of the whole world, from 180° W and the north pole, each point `channels` bytes. */
export interface Raster {
  width: number
  height: number
  channels: number
  data: Uint8Array
}
/** Heights and the light on them, or the picture from space alone. */
export type Pictures = { heights: Raster; light: Raster } | { earth: Raster }

/** The height that a stored level stands for. Level 128 and up is land. */
export const metersOf = (level: number) => (level >= 128 ? ((level - 128) / 127) ** 2 * 8000 : -(((127 - level) / 127) ** 2) * 10000)

const rgb = (hex: string): Rgb => [1, 3, 5].map((n) => parseInt(hex.slice(n, n + 2), 16)) as unknown as Rgb

function colorAt(stops: Stops, meters: number): Rgb {
  const next = stops.findIndex(([m]) => m >= meters)
  if (next === 0) return rgb(stops[0]![1])
  if (next < 0) return rgb(stops.at(-1)![1])
  const [[low, a], [high, b]] = [stops[next - 1]!, stops[next]!]
  const part = (meters - low) / (high - low)
  const [from, to] = [rgb(a), rgb(b)]
  return [0, 1, 2].map((n) => from[n]! + (to[n]! - from[n]!) * part) as unknown as Rgb
}

/** The color of each of the 256 levels, as red, green, blue, red … */
export function levelColors(style: ReliefStyle): Float32Array {
  const { sea, land }: Look = RELIEF_STYLES[style]
  const out = new Float32Array(768)
  if (sea && land) for (let level = 0; level < 256; level++) out.set(colorAt(level < 128 ? sea : land, metersOf(level)), level * 3)
  return out
}

/**
 * Paint what a view holds as a square of `size` points a side, as red, green,
 * blue and opacity. Points off the map stay clear.
 */
export function paintRelief(pictures: Pictures, style: ReliefStyle, projection: Projection, view: ViewState, size: number): Uint8ClampedArray<ArrayBuffer> {
  const out = new Uint8ClampedArray(size * size * 4)
  const look: Look = RELIEF_STYLES[style]
  const colors = levelColors(style)
  const main = "earth" in pictures ? pictures.earth : pictures.heights
  const light = "earth" in pictures ? undefined : pictures.light
  const { width, height } = main
  const reach = 1 / view.zoom
  const place = (n: number) => ((2 * (n + 0.5)) / size - 1) * reach
  const mercator = projection.kind === "mercator"
  // On a Mercator map a row has one latitude and a column one longitude.
  const lats = mercator ? Float64Array.from({ length: size }, (_, n) => unproject(projection, { x: 0, y: view.center.y + place(n) })?.lat ?? NaN) : undefined
  const lons = mercator ? Float64Array.from({ length: size }, (_, n) => unproject(projection, { x: view.center.x + place(n), y: 0 })?.lon ?? NaN) : undefined
  /** Between the four points around a place. Around the date line it goes on at the other side. */
  const between = ({ data, channels }: Raster, x: number, y: number, channel: number) => {
    const [left, top] = [Math.floor(x), Math.floor(y)]
    const [fx, fy] = [x - left, y - top]
    const column = (n: number) => (n + width) % width
    const row = (n: number) => Math.min(height - 1, Math.max(0, n)) * width
    const at = (c: number, r: number) => data[(r + c) * channels + channel]!
    const [c0, c1, r0, r1] = [column(left), column(left + 1), row(top), row(top + 1)]
    return (at(c0, r0) * (1 - fx) + at(c1, r0) * fx) * (1 - fy) + (at(c0, r1) * (1 - fx) + at(c1, r1) * fx) * fy
  }
  for (let j = 0; j < size; j++) {
    for (let i = 0; i < size; i++) {
      let lat: number, lon: number
      if (lats && lons) [lat, lon] = [lats[j]!, lons[i]!]
      else {
        const p = unproject(projection, { x: view.center.x + place(i), y: view.center.y + place(j) })
        if (!p) continue
        ;({ lat, lon } = p)
      }
      if (!(lat >= -90 && lat <= 90) || Number.isNaN(lon)) continue
      const [x, y] = [((lon + 180) / 360) * width - 0.5, ((90 - lat) / 180) * height - 0.5]
      const to = (j * size + i) * 4
      if (light) {
        const level = Math.round(between(main, x, y, 0))
        const shine = ((between(light, x, y, 0) - 128) / 128) * look.light
        for (let n = 0; n < 3; n++) {
          const c = colors[level * 3 + n]!
          out[to + n] = shine < 0 ? c * (1 + shine * 0.7) : c + (255 - c) * shine * 0.35
        }
      } else {
        const c = [0, 1, 2].map((n) => between(main, x, y, n)) as unknown as Rgb
        const gray = c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
        for (let n = 0; n < 3; n++) out[to + n] = (gray + (c[n]! - gray) * (look.color ?? 1)) * (look.dim ?? 1)
      }
      out[to + 3] = 255
    }
  }
  return out
}
