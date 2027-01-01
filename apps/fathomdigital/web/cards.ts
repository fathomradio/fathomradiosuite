// Cards for slow-scan pictures: what is on them, and what they say to whom.
// Places and sizes are shares of the picture, so a card fits every format.

import { DIGITAL_FORMATS } from "./digital.ts"
import { toBase64 } from "./keep.ts"
import { readAll, saveAll } from "./store.ts"
import { bandOf, utcMinute } from "./shots.ts"

/** Name, width, height and seconds of each format. A test of the server holds this against the encoder. */
export const FORMATS: Record<string, readonly [name: string, width: number, height: number, seconds: number]> = {
  "martin-1": ["Martin 1", 320, 256, 114.3],
  "martin-2": ["Martin 2", 320, 256, 58.1],
  "scottie-1": ["Scottie 1", 320, 256, 109.6],
  "scottie-2": ["Scottie 2", 320, 256, 71.1],
  "scottie-dx": ["Scottie DX", 320, 256, 268.9],
  "robot-bw-8": ["Robot B&W 8", 160, 120, 8.0],
  "robot-bw-12": ["Robot B&W 12", 160, 120, 12.0],
  "robot-12": ["Robot 12", 160, 120, 12.0],
  "robot-24": ["Robot 24", 160, 120, 24.0],
  "robot-36": ["Robot 36", 320, 240, 36.0],
  "robot-72": ["Robot 72", 320, 240, 72.0],
  "sc2-60": ["SC2-60", 320, 256, 61.5],
  "sc2-120": ["SC2-120", 320, 256, 121.7],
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
  "mp-73": ["MP 73", 320, 256, 73.0],
  "mp-115": ["MP 115", 320, 256, 115.5],
  "mp-140": ["MP 140", 320, 256, 139.5],
  "mp-175": ["MP 175", 320, 256, 175.4],
  "mr-73": ["MR 73", 320, 256, 73.3],
  "mr-90": ["MR 90", 320, 256, 90.2],
  "mr-115": ["MR 115", 320, 256, 115.3],
  "mr-140": ["MR 140", 320, 256, 140.4],
  "mr-175": ["MR 175", 320, 256, 175.2],
  "ml-180": ["ML 180", 640, 496, 180.2],
  "ml-240": ["ML 240", 640, 496, 239.7],
  "ml-280": ["ML 280", 640, 496, 280.4],
  "ml-320": ["ML 320", 640, 496, 320.1],
  "fax480": ["FAX480", 512, 480, 138.6],
}
export type Format = keyof typeof FORMATS
/** The same for a digital picture too. */
export const formatOf = (format: Format) => FORMATS[format] ?? DIGITAL_FORMATS[format]!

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

export const FIELDS = ["mycall", "mygrid", "myname", "call", "grid", "name", "place", "report", "band", "mhz", "mode", "date", "time"] as const
export type Fields = Partial<Record<(typeof FIELDS)[number], string>>

/** What the logger knows about a station. An empty text was not found. */
export type Known = { call: string; name: string; place: string; grid: string; source: string }

/** The contact with what was found in the fields that were left empty. Nothing when another station is there by now. */
export function filled(contact: Fields, known: Known): { contact: Fields; said: string } {
  if (contact.call?.trim().toUpperCase() !== known.call) return { contact, said: "" }
  const new_ = (["name", "place", "grid"] as const).filter((f) => known[f] && !contact[f]?.trim())
  if (!new_.length) return { contact, said: "Nothing new was found" }
  return {
    contact: { ...contact, ...Object.fromEntries(new_.map((f) => [f, known[f].slice(0, 32)])) },
    said: `Filled in ${new_.join(", ")}${known.source && ` from ${known.source}`}`,
  }
}

/** What is known without being typed. */
export const knownFields = (ms: number, dialHz: number | null, format: Format): Fields => {
  const utc = utcMinute(ms)
  const band = dialHz ? bandOf(dialHz) : null
  return { ...(band && { band }), ...(dialHz && { mhz: (dialHz / 1e6).toFixed(3) }), mode: formatOf(format)[0], date: utc.slice(0, 10), time: utc.slice(11) }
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

const LETTER = "FathomDigital cards 1"
/** A file of cards may be this long. */
export const LARGEST_FILE = 60_000_000

/** Cards as text, with their images inside, for another computer. */
export async function writeCards(cards: Card[]): Promise<string> {
  const inside = async (image: Blob | null) => image && { type: image.type, data: await toBase64(image) }
  const all = await Promise.all(cards.map(async ({ key: _, ...c }) => ({
    ...c,
    back: { ...c.back, image: await inside(c.back.image) },
    layers: await Promise.all(c.layers.map(async (l) => (l.kind === "image" ? { ...l, image: await inside(l.image) } : l))),
  })))
  return JSON.stringify({ format: LETTER, cards: all }, null, 1)
}

/** The cards of such a file, with keys after `last`. Whatever is not as it should be is refused as a whole, and says where. */
export function parseCards(text: string, last: number): Card[] {
  const no = (what: string): never => {
    throw Error(what)
  }
  type Loose = Record<string, unknown>
  const object = (v: unknown, what: string) => (typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Loose) : no(what))
  let file: Loose
  try {
    file = object(JSON.parse(text), "")
  } catch {
    return no("This file does not hold cards")
  }
  if (file.format !== LETTER || !Array.isArray(file.cards)) return no("This file does not hold cards")
  if (!file.cards.length || file.cards.length > MOST_CARDS) return no(`A file holds 1 to ${MOST_CARDS} cards`)
  return file.cards.map((v: unknown, n) => {
    const at = `Card ${n + 1}`
    const c = object(v, at)
    const number = (v: unknown, low: number, high: number) => (typeof v === "number" && v >= low && v <= high ? v : no(`${at} has a number out of range`))
    const words = (v: unknown, most: number) => (typeof v === "string" && v.length <= most ? v : no(`${at} has text that is missing or too long`))
    const color = (v: unknown) => (typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v) ? v : no(`${at} has an invalid color`))
    const oneOf = <T extends string>(v: unknown, all: readonly T[]) => (all.includes(v as T) ? (v as T) : no(`${at} has an unknown choice`))
    const image = (v: unknown): Blob | null => {
      if (v === null) return null
      const { type, data } = object(v, at)
      // Only what the window itself writes. A drawing with scripts is none.
      if (type !== "image/png") return no(`${at} has an image that is not PNG`)
      let raw = ""
      try {
        raw = atob(words(data, LARGEST_FILE))
      } catch {
        return no(`${at} has a damaged image`)
      }
      return new Blob([Uint8Array.from(raw, (l) => l.charCodeAt(0))], { type })
    }
    const back = object(c.back, at)
    if (!Array.isArray(c.layers) || c.layers.length > MOST_LAYERS) return no(`${at} has too many layers`)
    return {
      key: last + n + 1, stage: oneOf(c.stage, Object.keys(STAGES) as Stage[]), name: words(c.name, 32),
      back: { color: color(back.color), image: image(back.image), zoom: number(back.zoom, 1, 5), x: number(back.x, -1, 1), y: number(back.y, -1, 1) },
      layers: c.layers.map((v: unknown, n): Layer => {
        const l = object(v, at)
        const placed = { id: n + 1, x: number(l.x, 0, 1), y: number(l.y, 0, 1), size: number(l.size, 0.04, 1) }
        if (oneOf(l.kind, ["text", "image"]) === "image") return { kind: "image", ...placed, image: image(l.image) }
        return {
          kind: "text", ...placed, text: words(l.text, 200), color: color(l.color), outline: l.outline === null ? null : color(l.outline),
          font: oneOf(l.font, Object.keys(FONTS) as (keyof typeof FONTS)[]), bold: l.bold === true, align: oneOf(l.align, ["left", "center", "right"]),
        }
      }),
    }
  })
}

const DB = "fathom.digital.cards"
const isCard = (c: Card) => c.stage in STAGES && typeof c.name === "string" && Array.isArray(c.layers) && typeof c.back?.color === "string"
export const readCards = async () => {
  const kept = (await readAll<Card>(DB)).filter(isCard).slice(0, MOST_CARDS)
  return kept.length ? kept : firstCards()
}
export const saveCards = (cards: Card[]) => saveAll(DB, cards)
