/**
 * Street maps drawn from vector tiles in the OpenMapTiles schema, made from
 * OpenStreetMap data. This reads tiles that an app brings, picks the ones in
 * view, paints one on a canvas in a chosen style and picks the names to show.
 * It asks nobody for a tile: the app decides where they come from.
 */

import { isDaylight, type LatLon } from "./geo.ts"
import type { Projection } from "./projection.ts"
import type { ViewState } from "./view.ts"

/** The licenses ask for it wherever a street map is shown. */
export const STREETS_ATTRIBUTION = "Streets: © OpenMapTiles, data © OpenStreetMap contributors (ODbL)"

/** The closest tiles asked for. The map does not zoom in far enough for more. */
export const STREETS_MAX_Z = 11

interface Palette {
  name: string
  dark: boolean
  land: string
  wood: string
  grass: string
  ice: string
  sand: string
  town: string
  water: string
  border: string
  motorway: string
  major: string
  rail: string
  /** Names, and the edge around their letters. */
  ink: string
  halo: string
}

export const STREET_STYLES = {
  day: { name: "Day", dark: false, land: "#f4f1ea", wood: "#cfe3c3", grass: "#e0ecd2", ice: "#ffffff", sand: "#f3e8c6", town: "#e6e0d6", water: "#a9cfe3", border: "#8a6f96", motorway: "#e08a4f", major: "#f2c879", rail: "#a5a09a", ink: "#2b2b2b", halo: "#ffffff" },
  pale: { name: "Pale", dark: false, land: "#f7f7f5", wood: "#e9efe6", grass: "#eef2ea", ice: "#ffffff", sand: "#f4f1e7", town: "#ecebe8", water: "#d3dfe5", border: "#a8a4ad", motorway: "#c9c2b6", major: "#dcd7cd", rail: "#d0cdc8", ink: "#4a4a4a", halo: "#ffffff" },
  paper: { name: "Paper", dark: false, land: "#f1e6cf", wood: "#d6d3a8", grass: "#e2dcb6", ice: "#faf6ea", sand: "#ecd9ae", town: "#e2d0b0", water: "#b9c9bd", border: "#8c5a3c", motorway: "#a8503a", major: "#c98d5e", rail: "#9b8a70", ink: "#3b2a1a", halo: "#f1e6cf" },
  contrast: { name: "High contrast", dark: false, land: "#ffffff", wood: "#d9f0d0", grass: "#ecf7e4", ice: "#ffffff", sand: "#fff6cc", town: "#dddddd", water: "#5aa9dd", border: "#7a007a", motorway: "#c40000", major: "#d98200", rail: "#555555", ink: "#000000", halo: "#ffffff" },
  dark: { name: "Dark", dark: true, land: "#1b2026", wood: "#1f2b25", grass: "#20292a", ice: "#39424a", sand: "#2b2a25", town: "#262c33", water: "#0f1720", border: "#77688a", motorway: "#9a6a3c", major: "#5d5140", rail: "#3c434b", ink: "#d7dde3", halo: "#12161b" },
  gray: { name: "Dark gray", dark: true, land: "#262626", wood: "#2b2d2b", grass: "#2c2e2c", ice: "#4a4a4a", sand: "#31302d", town: "#303030", water: "#171717", border: "#7a7a7a", motorway: "#6f6f6f", major: "#4f4f4f", rail: "#414141", ink: "#cccccc", halo: "#1a1a1a" },
  blueprint: { name: "Blueprint", dark: true, land: "#16345c", wood: "#1a3d66", grass: "#1a3a63", ice: "#3b5f8c", sand: "#1f406a", town: "#1f4474", water: "#0f2644", border: "#9db8da", motorway: "#dfeaf7", major: "#7f9fc6", rail: "#4b6d99", ink: "#eaf2fb", halo: "#10294a" },
  red: { name: "Night red", dark: true, land: "#170606", wood: "#1b0808", grass: "#1a0808", ice: "#2c1010", sand: "#200a0a", town: "#260c0c", water: "#090202", border: "#7a2a2a", motorway: "#8a2f2f", major: "#571e1e", rail: "#3a1414", ink: "#d05050", halo: "#0d0303" },
} as const satisfies Record<string, Palette>
export type StreetStyle = keyof typeof STREET_STYLES

/** What the operator chose for the street map. An app stores it. */
export interface StreetChoice {
  on: boolean
  style: StreetStyle
  /** Take `nightStyle` while the sun is down at home. */
  atNight: boolean
  nightStyle: StreetStyle
  /** 0.3 to 1.5. 1 is the usual. */
  brightness: number
  names: boolean
}
export const DEFAULT_STREETS: StreetChoice = { on: false, style: "day", atNight: false, nightStyle: "dark", brightness: 1, names: true }

/** Read a stored choice. Each unreadable part becomes the usual one, which is off. */
export function parseStreets(json: string | null | undefined): StreetChoice {
  let v: Record<string, unknown> = {}
  try {
    const data: unknown = JSON.parse(json ?? "")
    if (typeof data === "object" && data !== null) v = data as Record<string, unknown>
  } catch {
    // Nothing stored, or damaged.
  }
  const usual = DEFAULT_STREETS
  const flag = (of: unknown, or: boolean) => (typeof of === "boolean" ? of : or)
  const style = (of: unknown, or: StreetStyle) => (typeof of === "string" && Object.hasOwn(STREET_STYLES, of) ? (of as StreetStyle) : or)
  const brightness = typeof v.brightness === "number" && Number.isFinite(v.brightness) ? Math.min(1.5, Math.max(0.3, v.brightness)) : usual.brightness
  return { on: flag(v.on, usual.on), style: style(v.style, usual.style), atNight: flag(v.atNight, usual.atNight), nightStyle: style(v.nightStyle, usual.nightStyle), brightness, names: flag(v.names, usual.names) }
}

/** The style for now. Without a home there is no night. */
export const styleNow = (choice: StreetChoice, home: LatLon | undefined, now: Date): StreetStyle =>
  choice.atNight && home && !isDaylight(home, now) ? choice.nightStyle : choice.style

export interface TileId {
  z: number
  x: number
  y: number
}
export const tileKey = ({ z, x, y }: TileId) => `${z}/${x}/${y}`

/** A tile and where its north-west corner lies, in projected units. */
export interface PlacedTile extends TileId {
  left: number
  top: number
  size: number
}

const sizeAt = (z: number) => 2 / 2 ** z

/**
 * The tiles in view of a Mercator map that is `width` screen pixels wide,
 * those in the middle first. Around home, without a grid of tiles, there are none.
 */
export function tilesInView(projection: Projection, view: ViewState, width: number): PlacedTile[] {
  if (projection.kind !== "mercator") return []
  // One tile covers some 360 to 720 pixels.
  const z = Math.min(STREETS_MAX_Z, Math.max(0, Math.round(Math.log2((view.zoom * width) / 512))))
  const size = sizeAt(z)
  const count = 2 ** z
  const reach = 1 / view.zoom
  const shift = (projection.centerLon ?? 0) / 180
  const { x: cx, y: cy } = view.center
  const out: PlacedTile[] = []
  const first = (at: number) => Math.floor((at + 1) / size + 1e-9)
  const last = (at: number) => Math.ceil((at + 1) / size - 1e-9) - 1
  for (let row = Math.max(0, first(cy - reach)); row <= Math.min(count - 1, last(cy + reach)); row++) {
    for (let column = first(Math.max(-1, cx - reach) + shift); column <= last(Math.min(1, cx + reach) + shift); column++) {
      out.push({ z, x: ((column % count) + count) % count, y: row, left: column * size - 1 - shift, top: row * size - 1, size })
    }
  }
  const far = (t: PlacedTile) => Math.hypot(t.left + size / 2 - cx, t.top + size / 2 - cy)
  return out.sort((a, b) => far(a) - far(b))
}

/** The tile that holds this one `up` levels farther out, in the same place on the map. */
export function parentTile(tile: PlacedTile, up: number): PlacedTile | undefined {
  const z = tile.z - up
  if (z < 0) return undefined
  const [x, y, size] = [tile.x >> up, tile.y >> up, sizeAt(z)]
  return { z, x, y, size, left: tile.left - (tile.x - x * 2 ** up) * tile.size, top: tile.top - (tile.y - y * 2 ** up) * tile.size }
}

type Value = string | number | boolean
export interface TileFeature {
  /** 1 a point, 2 a line, 3 an area. */
  kind: number
  tags: Record<string, Value>
  /** Lines or rings, each as x, y, x, y …, in units of the tile, 0 to `extent`. */
  parts: number[][]
}
export interface TileLayer {
  extent: number
  features: TileFeature[]
}
export type StreetTile = Record<string, TileLayer>

const DRAWN = new Set(["landcover", "landuse", "park", "water", "waterway", "boundary", "transportation", "place"])
/** More in one tile is not a map. */
const MOST_BYTES = 8 << 20

/** One message of the protocol buffers format. */
class Reader {
  private at = 0
  private readonly bytes: Uint8Array
  constructor(bytes: Uint8Array) {
    this.bytes = bytes
  }
  get more() {
    return this.at < this.bytes.length
  }
  number(): number {
    let [value, scale] = [0, 1]
    for (let n = 0; n < 10; n++) {
      const byte = this.bytes[this.at++]
      if (byte === undefined) break
      value += (byte & 127) * scale
      if (byte < 128) return value
      scale *= 128
    }
    throw new Error("The tile is damaged")
  }
  part(): Uint8Array {
    const size = this.number()
    if (this.at + size > this.bytes.length) throw new Error("The tile is damaged")
    return this.bytes.subarray(this.at, (this.at += size))
  }
  /** The number of a field and how it is written. */
  field(): [number, number] {
    const key = this.number()
    return [Math.floor(key / 8), key & 7]
  }
  skip(way: number) {
    if (way === 0) this.number()
    else if (way === 1) this.at += 8
    else if (way === 2) this.part()
    else if (way === 5) this.at += 4
    else throw new Error("The tile is damaged")
  }
  fixed(size: 4 | 8): number {
    const view = new DataView(this.bytes.buffer, this.bytes.byteOffset + this.at, size)
    this.at += size
    return size === 4 ? view.getFloat32(0, true) : view.getFloat64(0, true)
  }
}
const text = new TextDecoder()
const signed = (n: number) => (n % 2 ? -(n + 1) / 2 : n / 2)
const numbers = (bytes: Uint8Array) => {
  const from = new Reader(bytes)
  const out: number[] = []
  while (from.more) out.push(from.number())
  return out
}

function readValue(bytes: Uint8Array): Value {
  const from = new Reader(bytes)
  let value: Value = ""
  while (from.more) {
    const [field, way] = from.field()
    if (field === 1 && way === 2) value = text.decode(from.part())
    else if (field === 2 && way === 5) value = from.fixed(4)
    else if (field === 3 && way === 1) value = from.fixed(8)
    else if ((field === 4 || field === 5) && way === 0) value = from.number()
    else if (field === 6 && way === 0) value = signed(from.number())
    else if (field === 7 && way === 0) value = from.number() !== 0
    else from.skip(way)
  }
  return value
}

/** Moves, lines and closings as lists of points. */
function readShape(commands: number[]): number[][] {
  const parts: number[][] = []
  let [x, y, n] = [0, 0, 0]
  let line: number[] | undefined
  while (n < commands.length) {
    const [what, times] = [commands[n]! & 7, commands[n]! >> 3]
    n++
    if (what === 7) {
      if (line) line.push(line[0]!, line[1]!)
      continue
    }
    if (what !== 1 && what !== 2) throw new Error("The tile is damaged")
    for (let i = 0; i < times && n + 1 < commands.length; i++) {
      x += signed(commands[n++]!)
      y += signed(commands[n++]!)
      if (what === 1) parts.push((line = []))
      line?.push(x, y)
    }
  }
  return parts
}

/** Read a tile in Mapbox Vector Tile format, version 2. Only the layers that are drawn are kept. */
export function readTile(bytes: Uint8Array): StreetTile {
  if (bytes.length > MOST_BYTES) throw new Error("The tile is too large")
  const tile: StreetTile = {}
  const all = new Reader(bytes)
  while (all.more) {
    const [field, way] = all.field()
    if (field !== 3 || way !== 2) {
      all.skip(way)
      continue
    }
    const from = new Reader(all.part())
    let [name, extent] = ["", 4096]
    const [keys, values, raw]: [string[], Uint8Array[], Uint8Array[]] = [[], [], []]
    while (from.more) {
      const [inner, how] = from.field()
      if (inner === 1 && how === 2) name = text.decode(from.part())
      else if (inner === 2 && how === 2) raw.push(from.part())
      else if (inner === 3 && how === 2) keys.push(text.decode(from.part()))
      else if (inner === 4 && how === 2) values.push(from.part())
      else if (inner === 5 && how === 0) extent = from.number()
      else from.skip(how)
    }
    if (!DRAWN.has(name) || !(extent > 0)) continue
    // Names come in some 60 languages. Those not shown are not read.
    const wanted = keys.map((key) => !key.startsWith("name") || key === "name" || key === "name:en" || key === "name:latin")
    const features = raw.map((bytes): TileFeature => {
      const one = new Reader(bytes)
      const feature: TileFeature = { kind: 0, tags: {}, parts: [] }
      while (one.more) {
        const [inner, how] = one.field()
        if (inner === 2 && how === 2) {
          const pairs = numbers(one.part())
          for (let n = 0; n + 1 < pairs.length; n += 2) {
            const value = values[pairs[n + 1]!]
            if (wanted[pairs[n]!] && value) feature.tags[keys[pairs[n]!]!] = readValue(value)
          }
        } else if (inner === 3 && how === 0) feature.kind = one.number()
        else if (inner === 4 && how === 2) feature.parts = readShape(numbers(one.part()))
        else one.skip(how)
      }
      return feature
    })
    tile[name] = { extent, features }
  }
  return tile
}

/** What painting needs of a canvas. */
export type Painter = Pick<CanvasRenderingContext2D, "fillStyle" | "strokeStyle" | "lineWidth" | "lineJoin" | "lineCap" | "fillRect" | "beginPath" | "moveTo" | "lineTo" | "fill" | "stroke" | "setLineDash">

const COVER: Record<string, "wood" | "grass" | "ice" | "sand"> = { wood: "wood", grass: "grass", farmland: "grass", ice: "ice", sand: "sand" }
/** Roads from the widest, with the pixels that each takes. */
const ROADS: [classes: string[], color: "motorway" | "major" | "rail", width: number][] = [
  [["rail", "transit"], "rail", 0.7],
  [["tertiary"], "major", 0.6],
  [["secondary"], "major", 0.9],
  [["primary"], "major", 1.3],
  [["trunk"], "motorway", 1.4],
  [["motorway"], "motorway", 1.9],
]

/**
 * Paint a tile on a canvas of `pixels` a side, with `margin` more around it,
 * so that no gap shows between two neighbors. Far out, at a low `z`, lines are thinner.
 */
export function paintTile(to: Painter, tile: StreetTile, style: StreetStyle, pixels: number, margin = 0, z = STREETS_MAX_Z): void {
  const look: Palette = STREET_STYLES[style]
  const thin = Math.min(1, Math.max(0.4, z / 11))
  const layer = (name: string, color: string, only: (f: TileFeature) => boolean, width?: number) => {
    const { extent, features } = tile[name] ?? { extent: 1, features: [] }
    const scale = pixels / extent
    to.beginPath()
    for (const feature of features) {
      if (feature.kind !== (width === undefined ? 3 : 2) || !only(feature)) continue
      for (const part of feature.parts) for (let n = 0; n + 1 < part.length; n += 2) {
        const [x, y] = [part[n]! * scale + margin, part[n + 1]! * scale + margin]
        if (n) to.lineTo(x, y)
        else to.moveTo(x, y)
      }
    }
    if (width === undefined) {
      to.fillStyle = color
      to.fill("evenodd")
    } else {
      to.strokeStyle = color
      to.lineWidth = (width * thin * pixels) / 512
      to.stroke()
    }
  }
  const any = () => true
  to.lineJoin = "round"
  to.lineCap = "round"
  to.setLineDash([])
  to.fillStyle = look.land
  to.fillRect(0, 0, pixels + 2 * margin, pixels + 2 * margin)
  for (const kind of ["grass", "wood", "sand", "ice"] as const) layer("landcover", look[kind], (f) => COVER[String(f.tags.class)] === kind)
  layer("landuse", look.town, (f) => ["residential", "commercial", "industrial", "retail"].includes(String(f.tags.class)))
  layer("water", look.water, (f) => f.tags.brunnel !== "tunnel")
  layer("waterway", look.water, any, 1)
  for (const [classes, color, width] of ROADS) layer("transportation", look[color], (f) => classes.includes(String(f.tags.class)) && f.tags.brunnel !== "tunnel", width)
  to.setLineDash([pixels / 100, pixels / 130])
  layer("boundary", look.border, (f) => f.tags.admin_level === 4 && f.tags.maritime !== 1, 0.8)
  to.setLineDash([])
  layer("boundary", look.border, (f) => Number(f.tags.admin_level) <= 2 && f.tags.maritime !== 1, 1.3)
}

/** A name on the street map, at a place in projected units. */
export interface StreetLabel {
  name: string
  x: number
  y: number
  /** Screen pixels. */
  size: number
}

const PLACES: Record<string, { order: number; size: number }> = {
  country: { order: 1, size: 16 }, state: { order: 2, size: 14 }, province: { order: 2, size: 14 },
  city: { order: 3, size: 14 }, town: { order: 4, size: 12 }, village: { order: 5, size: 11 },
}

/** The names to show, the larger places first, with none over another. */
export function streetLabels(tiles: readonly { at: PlacedTile; tile: StreetTile }[], view: ViewState, width: number, most = 70): StreetLabel[] {
  const pixel = 2 / view.zoom / width
  const reach = 1 / view.zoom
  const found: (StreetLabel & { order: number })[] = []
  for (const { at, tile } of tiles) {
    const { extent, features } = tile.place ?? { extent: 1, features: [] }
    for (const { tags, parts } of features) {
      const kind = PLACES[String(tags.class)]
      const name = tags["name:en"] ?? tags["name:latin"] ?? tags.name
      if (!kind || typeof name !== "string" || !name) continue
      for (const [px, py] of parts) {
        // A place beside the edge is in the next tile too.
        if (px === undefined || py === undefined || px < 0 || py < 0 || px >= extent || py >= extent) continue
        const [x, y] = [at.left + (px / extent) * at.size, at.top + (py / extent) * at.size]
        if (Math.abs(x - view.center.x) > reach || Math.abs(y - view.center.y) > reach) continue
        found.push({ name: name.slice(0, 60), x, y, size: kind.size, order: kind.order * 1000 + (Number(tags.rank) || 99) })
      }
    }
  }
  const taken: [number, number, number, number][] = []
  const out: StreetLabel[] = []
  for (const { order: _, ...label } of found.sort((a, b) => a.order - b.order)) {
    if (out.length >= most) break
    const [w, h] = [(label.name.length * label.size * 0.3 + 4) * pixel, (label.size * 0.7 + 2) * pixel]
    if (taken.some(([x, y, tw, th]) => Math.abs(x - label.x) < w + tw && Math.abs(y - label.y) < h + th)) continue
    taken.push([label.x, label.y, w, h])
    out.push(label)
  }
  return out
}

/** The tiles of a box at one level. `east` is the larger: a box over the date line goes past 180. */
export function tilesOfBox(box: { south: number; north: number; west: number; east: number }, z: number): TileId[] {
  const count = 2 ** z
  const row = (lat: number) => {
    const r = (Math.min(85.05, Math.max(-85.05, lat)) * Math.PI) / 180
    return Math.min(count - 1, Math.max(0, Math.floor(((1 - Math.asinh(Math.tan(r)) / Math.PI) / 2) * count)))
  }
  const [from, to] = [Math.floor(((box.west + 180) / 360) * count), Math.ceil(((box.east + 180) / 360) * count) - 1]
  const out: TileId[] = []
  for (let y = row(box.north); y <= row(box.south); y++) for (let x = from; x <= Math.min(Math.max(from, to), from + count - 1); x++) out.push({ z, x: ((x % count) + count) % count, y })
  return out
}
