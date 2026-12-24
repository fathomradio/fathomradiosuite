// Cards for slow-scan pictures: what is on them, and what they say to whom.
// Places and sizes are shares of the picture, so a card fits every format.

import { readAll, saveAll } from "./store.ts"
import { bandOf, utcMinute } from "./shots.ts"

/** Name, width, height and seconds of each format. A test of the server holds this against the encoder. */
export const FORMATS: Record<string, readonly [name: string, width: number, height: number, seconds: number]> = {
  "martin-1": ["Martin 1", 320, 256, 114.3],
  "martin-2": ["Martin 2", 320, 256, 58.1],
  "scottie-1": ["Scottie 1", 320, 256, 109.6],
  "scottie-2": ["Scottie 2", 320, 256, 71.1],
  "scottie-dx": ["Scottie DX", 320, 256, 268.9],
  "robot-36": ["Robot 36", 320, 240, 36.0],
  "robot-72": ["Robot 72", 320, 240, 72.0],
  "sc2-180": ["SC2-180", 320, 256, 182.0],
  "p3": ["P3", 640, 496, 203.0],
  "p5": ["P5", 640, 496, 304.6],
  "p7": ["P7", 640, 496, 406.1],
  "pd-50": ["PD 50", 320, 256, 49.7],
  "pd-90": ["PD 90", 320, 256, 90.0],
  "pd-120": ["PD 120", 640, 496, 126.1],
  "pd-160": ["PD 160", 512, 400, 160.9],
  "pd-180": ["PD 180", 640, 496, 187.1],
  "pd-240": ["PD 240", 640, 496, 248.0],
  "pd-290": ["PD 290", 800, 616, 288.7],
}
export type Format = keyof typeof FORMATS

export const STAGES = { cq: "CQ", reply: "Reply", report: "Report", end: "73" } as const
export type Stage = keyof typeof STAGES

interface Placed {
  id: number
  /** From the left and from the top, 0 to 1. */
  x: number
  y: number
}
export interface TextLayer extends Placed {
  kind: "text"
  text: string
  /** The height of the letters. */
  size: number
  color: string
  /** The colour around the letters, or none. */
  outline: string | null
  font: keyof typeof FONTS
  bold: boolean
  align: "left" | "center" | "right"
}
/** An own image, or with none the newest picture that was received. */
export interface ImageLayer extends Placed {
  kind: "image"
  image: Blob | null
  /** Its height. */
  size: number
}
export type Layer = TextLayer | ImageLayer
/** A layer without its place in the list. */
export type NewLayer = Omit<TextLayer, "id"> | Omit<ImageLayer, "id">

export interface Card {
  key: number
  stage: Stage
  name: string
  back: { color: string; image: Blob | null; /** 1 just fills the card. */ zoom: number; /** Which part shows, −1 to 1. */ x: number; y: number }
  /** The last one is on top. */
  layers: Layer[]
}

export const FONTS = { sans: "sans-serif", serif: "serif", mono: "monospace" } as const
export const MOST_LAYERS = 12
export const MOST_CARDS = 24

const text = (id: number, words: string, y: number, size: number, more: Partial<TextLayer> = {}): TextLayer =>
  ({ kind: "text", id, text: words, x: 0.5, y, size, color: "#ffffff", outline: "#000000", font: "sans", bold: true, align: "center", ...more })

const card = (key: number, stage: Stage, color: string, layers: Layer[]): Card => ({ key, stage, name: STAGES[stage], back: { color, image: null, zoom: 1, x: 0, y: 0 }, layers })

/** One for each stage. */
export const firstCards = (): Card[] => [
  card(1, "cq", "#123a6b", [text(1, "CQ SSTV", 0.32, 0.2, { color: "#ffe14d" }), text(2, "{mycall}", 0.58, 0.2), text(3, "{mygrid}", 0.8, 0.12)]),
  card(2, "reply", "#0f4a3a", [{ kind: "image", id: 1, image: null, x: 0.76, y: 0.3, size: 0.4 }, text(2, "{call}", 0.3, 0.16, { x: 0.05, align: "left", color: "#ffe14d" }), text(3, "DE {mycall}", 0.68, 0.16), text(4, "{mygrid}", 0.86, 0.1)]),
  card(3, "report", "#4a2a5e", [text(1, "{call}", 0.24, 0.16, { color: "#ffe14d" }), text(2, "UR {report}", 0.48, 0.2), text(3, "DE {mycall}", 0.7, 0.14), text(4, "{band} {time} UTC", 0.88, 0.09)]),
  card(4, "end", "#5c2323", [text(1, "73 {call}", 0.32, 0.18, { color: "#ffe14d" }), text(2, "DE {mycall}", 0.58, 0.18), text(3, "{date}", 0.82, 0.1)]),
]

export const FIELDS = ["mycall", "mygrid", "myname", "call", "grid", "name", "report", "band", "mhz", "mode", "date", "time"] as const
export type Fields = Partial<Record<(typeof FIELDS)[number], string>>

/** What is known without being typed. */
export const knownFields = (ms: number, dialHz: number | null, format: Format): Fields => {
  const utc = utcMinute(ms)
  const band = dialHz ? bandOf(dialHz) : null
  return { ...(band && { band }), ...(dialHz && { mhz: (dialHz / 1e6).toFixed(3) }), mode: FORMATS[format]![0], date: utc.slice(0, 10), time: utc.slice(11) }
}

/**
 * The words of a layer. A field without a value stays as `{call}` while the
 * card is written. In the picture it is left out, and so is a line in which
 * nothing but such fields was asked for.
 */
export function fill(words: string, fields: Fields, editing: boolean): string {
  const lines = words.split("\n").flatMap((line) => {
    let [asked, given] = [0, 0]
    const full = line.replace(/\{([a-z]+)\}/g, (all, name: string) => {
      if (!(FIELDS as readonly string[]).includes(name)) return all
      asked++
      const value = fields[name as keyof Fields]?.trim()
      if (value) given++
      return value || (editing ? all : "")
    })
    if (editing) return [full]
    return asked && !given && !/[^\s]/.test(line.replace(/\{[a-z]+\}/g, "")) ? [] : [full.replace(/ {2,}/g, " ").trim()]
  })
  return lines.join("\n")
}

/** Everything the picture says. */
export const wordsOf = (c: Card, fields: Fields) => c.layers.flatMap((l) => (l.kind === "text" ? [fill(l.text, fields, false)] : [])).join("\n")

/** Where a background goes on a picture of `w` by `h`. It always covers all of it. */
export function backRect(iw: number, ih: number, w: number, h: number, back: Pick<Card["back"], "zoom" | "x" | "y">) {
  const scale = Math.max(w / iw, h / ih) * Math.max(1, back.zoom)
  const [dw, dh] = [iw * scale, ih * scale]
  return { x: ((w - dw) * (1 + back.x)) / 2, y: ((h - dh) * (1 + back.y)) / 2, w: dw, h: dh }
}

/** Move a layer towards the top, or with −1 to the bottom. */
export function reorder(layers: Layer[], id: number, by: 1 | -1): Layer[] {
  const at = layers.findIndex((l) => l.id === id)
  const to = at + by
  if (at < 0 || to < 0 || to >= layers.length) return layers
  const next = [...layers]
  ;[next[at], next[to]] = [next[to]!, next[at]!]
  return next
}
export const addLayer = (layers: Layer[], layer: NewLayer): Layer[] =>
  layers.length >= MOST_LAYERS ? layers : [...layers, { ...layer, id: Math.max(0, ...layers.map((l) => l.id)) + 1 } as Layer]

/** Red, green and blue in base64, as the server takes them. */
export function rgbText(rgba: Uint8ClampedArray): string {
  const rgb = new Uint8Array((rgba.length / 4) * 3)
  for (let from = 0, to = 0; from < rgba.length; from += 4, to += 3) {
    rgb[to] = rgba[from]!
    rgb[to + 1] = rgba[from + 1]!
    rgb[to + 2] = rgba[from + 2]!
  }
  let raw = ""
  for (let at = 0; at < rgb.length; at += 8190) raw += String.fromCharCode(...rgb.subarray(at, at + 8190))
  return btoa(raw)
}

const DB = "fathom.digital.cards"
const isCard = (c: Card) => c.stage in STAGES && typeof c.name === "string" && Array.isArray(c.layers) && typeof c.back?.color === "string"
export const readCards = async () => {
  const kept = (await readAll<Card>(DB)).filter(isCard).slice(0, MOST_CARDS)
  return kept.length ? kept : firstCards()
}
export const saveCards = (cards: Card[]) => saveAll(DB, cards)
