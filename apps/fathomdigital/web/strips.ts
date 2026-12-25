// Feld-Hell: the letters that came in, in lines of a paper strip.

import type { Heard } from "./api.ts"
import { utcMinute } from "./shots.ts"

/** Shades in a column, from the bottom to the top. */
export const SHADES = 28
/** Columns in a line: 17 letters, 6.8 seconds. */
export const LINE = 119
/** Lines that are kept: 45 minutes. */
const KEPT = 400

export interface Line {
  key: number
  atMs: number
  /** By columns, 255 the darkest. A new array each time there is more. */
  shades: Uint8Array
}

const isFull = (l: Line) => l.shades.length >= LINE * SHADES

/** What becomes of the lines, oldest first. A pause of the receiver starts a new one. */
export function takeColumns(lines: Line[], heard: Heard): Line[] {
  if (heard.type === "started" || heard.type === "away" || heard.type === "ended") {
    const last = lines.at(-1)
    return last && last.shades.length ? [...lines, { key: last.key + 1, atMs: 0, shades: new Uint8Array(0) }] : lines
  }
  if (heard.type !== "columns") return lines
  let more = Uint8Array.from(atob(heard.shades), (c) => c.charCodeAt(0))
  const next = [...lines]
  while (more.length) {
    let last = next.at(-1)
    if (!last || isFull(last)) next.push((last = { key: (last?.key ?? 0) + 1, atMs: heard.at_ms, shades: new Uint8Array(0) }))
    const now = more.subarray(0, LINE * SHADES - last.shades.length)
    const shades = new Uint8Array(last.shades.length + now.length)
    shades.set(last.shades)
    shades.set(now, last.shades.length)
    next[next.length - 1] = { ...last, atMs: last.shades.length ? last.atMs : heard.at_ms, shades }
    more = more.slice(now.length)
  }
  return next.slice(-KEPT)
}

/** Dots of a line as red, green, blue and clear: black on white, each column twice, one above the other. */
export function inked({ shades }: Line): Uint8ClampedArray<ArrayBuffer> {
  const rgba = new Uint8ClampedArray(LINE * 2 * SHADES * 4).fill(255)
  for (let at = 0; at < shades.length; at++) {
    const x = Math.floor(at / SHADES)
    const up = at % SHADES
    for (const y of [SHADES - 1 - up, 2 * SHADES - 1 - up]) rgba.fill(255 - shades[at]!, 4 * (y * LINE + x), 4 * (y * LINE + x) + 3)
  }
  return rgba
}

/** `hell-20261223T200915Z.png` */
export const stripName = (atMs: number) => `hell-${new Date(atMs).toISOString().replace(/[-:]|\.\d+/g, "")}.png`

/** What a screen reader says for a line, which it cannot read. */
export const about = (l: Line) => `Feld-Hell letters from ${utcMinute(l.atMs)}, to be read by eye`
