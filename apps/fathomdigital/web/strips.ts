// Hell: the letters that came in, in lines of a paper strip.

import type { Heard } from "./api.ts"
import { utcMinute } from "./shots.ts"

/** Shades in a column, from the bottom to the top. */
export const SHADES = 28
export type Hell = {
  name: string
  /** Columns in a line. */
  line: number
  /** How many times as wide as a shade is high a column is drawn. */
  wide: number
  /** Drawn twice, one above the other, because nothing says where a column begins. */
  twice: boolean
}

/** The kinds of Hell by mode. With a tone for each row, the pitch says where a dot belongs. */
export const HELL: Record<string, Hell> = {
  // 17 letters, 6.8 seconds. A dot is one and a half times as high as it is wide.
  hell: { name: "Feld-Hell", line: 119, wide: 8 / 3, twice: true },
  // 60 columns a second, 11 seconds.
  "hell-smt": { name: "S/MT-Hell", line: 640, wide: 0.5, twice: false },
  // 40 columns a second, 10 seconds.
  "hell-cmt": { name: "C/MT-Hell", line: 400, wide: 0.8, twice: false },
}

/** Rows of a line as it is drawn. */
export const rowsOf = (l: Line) => (HELL[l.mode]!.twice ? 2 : 1) * SHADES
/** Lines that are kept: 45 minutes. */
const KEPT = 400

export interface Line {
  key: number
  /** Which kind of Hell. */
  mode: string
  atMs: number
  /** By columns, 255 the darkest. A new array each time there is more. */
  shades: Uint8Array
}

const room = (l: Line) => HELL[l.mode]!.line * SHADES - l.shades.length

const fresh = (last: Line | undefined, mode: string, atMs: number): Line => ({ key: (last?.key ?? 0) + 1, mode, atMs, shades: new Uint8Array(0) })

/** What becomes of the lines, oldest first. A pause of the receiver starts a new one. */
export function takeColumns(lines: Line[], heard: Heard): Line[] {
  if (heard.type === "started" || heard.type === "away" || heard.type === "ended") {
    const last = lines.at(-1)
    return last && last.shades.length ? [...lines, fresh(last, last.mode, 0)] : lines
  }
  if (heard.type === "signal" && heard.mode in HELL) {
    const last = lines.at(-1)
    if (last?.mode === heard.mode) return lines
    return [...(last && !last.shades.length ? lines.slice(0, -1) : lines), fresh(last, heard.mode, 0)]
  }
  if (heard.type !== "columns") return lines
  let more = Uint8Array.from(atob(heard.shades), (c) => c.charCodeAt(0))
  const next = [...lines]
  while (more.length) {
    let last = next.at(-1)
    if (!last || room(last) <= 0) next.push((last = fresh(last, last?.mode ?? "hell", heard.at_ms)))
    const now = more.subarray(0, room(last))
    const shades = new Uint8Array(last.shades.length + now.length)
    shades.set(last.shades)
    shades.set(now, last.shades.length)
    next[next.length - 1] = { ...last, atMs: last.shades.length ? last.atMs : heard.at_ms, shades }
    more = more.slice(now.length)
  }
  return next.slice(-KEPT)
}

/** Dots of a line as red, green, blue and clear: black on white. */
export function inked(l: Line): Uint8ClampedArray<ArrayBuffer> {
  const { shades } = l
  const { line, twice } = HELL[l.mode]!
  const rgba = new Uint8ClampedArray(line * rowsOf(l) * 4).fill(255)
  for (let at = 0; at < shades.length; at++) {
    const x = Math.floor(at / SHADES)
    const up = at % SHADES
    for (const y of twice ? [SHADES - 1 - up, 2 * SHADES - 1 - up] : [SHADES - 1 - up]) rgba.fill(255 - shades[at]!, 4 * (y * line + x), 4 * (y * line + x) + 3)
  }
  return rgba
}

/** `hell-20261223T200915Z.png` */
export const stripName = (atMs: number) => `hell-${new Date(atMs).toISOString().replace(/[-:]|\.\d+/g, "")}.png`

/** What a screen reader says for a line, which it cannot read. */
export const about = (l: Line) => `${HELL[l.mode]!.name} letters from ${utcMinute(l.atMs)}, to be read by eye`
