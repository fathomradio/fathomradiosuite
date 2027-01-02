// Spectrum lines to screen columns.

import type { GlBody } from "@fathom/waterfall"

import type { Line } from "./api.ts"

/** The strongest bin under each of `width` columns that span `lowHz` to `topHz`. */
export function columns(line: Line, topHz: number, width: number, lowHz = 0): Uint8Array {
  const out = new Uint8Array(width)
  const binsPerColumn = (topHz - lowHz) / line.hz_per_bin / width
  const first = lowHz / line.hz_per_bin
  for (let x = 0; x < width; x++) {
    const from = Math.floor(first + x * binsPerColumn)
    const to = Math.max(from + 1, Math.floor(first + (x + 1) * binsPerColumn))
    let top = 0
    for (let bin = from; bin < to; bin++) top = Math.max(top, line.levels[bin] ?? 0)
    out[x] = top
  }
  return out
}

/** Even steps for the scale, about one for every 90 pixels. */
export function ticks(topHz: number, width: number, lowHz = 0): number[] {
  const step = [100, 200, 500, 1000].find((s) => (s / (topHz - lowHz)) * width >= 60) ?? 2000
  return Array.from({ length: Math.ceil(topHz / step) - 1 }, (_, n) => (n + 1) * step).filter((hz) => hz > lowHz)
}

/** Which way the tones count from the dial. Null in modes where the dial does not say it, such as FM. */
export function sideOf(mode: string): 1 | -1 | null {
  const name = mode.toUpperCase()
  return name.includes("USB") ? 1 : name.includes("LSB") ? -1 : null
}

/** Where on the air a tone is, and back again. */
export type Air = { dialHz: number; side: 1 | -1 }
export const onAir = (air: Air, hz: number) => air.dialHz + air.side * hz

/** `14 071.50`, in kHz. */
export function airText(hz: number, digits = 2): string {
  const [whole, part] = (hz / 1000).toFixed(digits).split(".")
  return whole!.replace(/\B(?=(\d{3})+$)/g, " ") + (part ? `.${part}` : "")
}

/** Marks at round frequencies on the air. The place counts from the dial. */
export function airTicks(air: Air, topHz: number, width: number, lowHz = 0): { hz: number; text: string }[] {
  const step = [100, 200, 500, 1000].find((s) => (s / (topHz - lowHz)) * width >= 80) ?? 2000
  const [low, high] = [onAir(air, lowHz), onAir(air, topHz)].sort((a, b) => a - b) as [number, number]
  const marks = []
  for (let at = Math.ceil((low + 1) / step) * step; at < high; at += step) marks.push({ hz: air.side * (at - air.dialHz), text: airText(at, step < 1000 ? 1 : 0) })
  return marks
}

/** The dial that brings what is at `hz` to `toHz`. */
export const dialFor = (air: Air, hz: number, toHz: number) => air.dialHz + air.side * (hz - toHz)

/** Lines on the screen for each line heard, from a slow look back to a fast close look. */
export const SPEEDS = [0.1, 0.25, 0.5, 1, 2, 3, 4]

/**
 * Turns lines heard into lines shown. Below 1, several become one that keeps
 * the strongest of each bin, so a short signal still shows. Above 1, each is
 * shown more than once.
 */
export class Pace {
  private due = 0
  private held: Line | null = null

  /** How often to show the line that comes back, or null when it waits. */
  push(line: Line, speed: number): { line: Line; times: number } | null {
    const held = this.held
    if (held && held.levels.length === line.levels.length && held.hz_per_bin === line.hz_per_bin) {
      line = { ...line, levels: line.levels.map((v, n) => Math.max(v, held.levels[n]!)) }
    }
    // The small part keeps ten tenths from being less than one.
    this.due += speed + 1e-9
    const times = Math.floor(this.due)
    if (!times) {
      this.held = line
      return null
    }
    this.due -= times
    this.held = null
    return { line, times }
  }
}

/** Between the bins when a bin is wider than a column, so a signal has soft edges. */
export function smoothColumns(line: Line, topHz: number, width: number, lowHz = 0): Uint8Array {
  const binsPerColumn = (topHz - lowHz) / line.hz_per_bin / width
  if (binsPerColumn >= 1) return columns(line, topHz, width, lowHz)
  const out = new Uint8Array(width)
  for (let x = 0; x < width; x++) {
    // A bin's level belongs to its middle.
    const at = Math.max(0, lowHz / line.hz_per_bin + (x + 0.5) * binsPerColumn - 0.5)
    const bin = Math.floor(at)
    const low = line.levels[bin] ?? 0
    out[x] = Math.round(low + (at - bin) * ((line.levels[bin + 1] ?? 0) - low))
  }
  return out
}

/** A line spans this many decibels. */
const SPAN_DB = 60

/** The colors for other limits: `floorDb` above the usual darkest level, and `spanDb` from dark to bright. */
export function limited(words: Uint32Array, floorDb: number, spanDb: number): Uint32Array {
  return words.map((_, level) => {
    const part = ((level / 255) * SPAN_DB - floorDb) / spanDb
    return words[Math.round(255 * Math.min(1, Math.max(0, part)))]!
  })
}

/** What draws the lines. They stand in a ring, and `head` is the newest. */
export type Body = { resize(width: number, rows: number): void; put(y: number, bytes: Uint8Array): void; draw(head: number, words: Uint32Array, id: string): void }

/** The range of every row and of the picture, so that a level is its place in the palette. */
const LEVELS: [number, number] = [0, 255]

/**
 * The rows on the GPU. A line's levels already count from the noise when it was
 * heard, so later noise does not change the colors of older lines.
 */
export function onGpu(gl: Pick<GlBody, "resize" | "putRow" | "setPalette" | "draw">): Body {
  return {
    resize: (width, rows) => gl.resize(width, rows),
    put: (y, bytes) => gl.putRow(y, bytes, LEVELS),
    draw(head, words, id) {
      gl.setPalette(id, words)
      gl.draw(head, ...LEVELS)
    },
  }
}

/** Where the waterfall can begin. Radios pass little under 200 Hz. */
export const LOWS_HZ = [0, 100, 200, 300, 500, 1000]

/** Seconds between time lines. 0 is none. */
export const GUIDES_S = [0, 10, 15, 30, 60]

/** Rows, newest first, on which another step of `seconds` began, and its time. Rows without a time have none. */
export function guides(times: (number | null)[], seconds: number): { row: number; text: string }[] {
  if (!seconds) return []
  const step = (at: number) => Math.floor(at / (1000 * seconds))
  return times.flatMap((at, row) => {
    const before = times[row + 1]
    if (at === null || before === null || before === undefined || step(at) <= step(before)) return []
    return [{ row, text: new Date(step(at) * 1000 * seconds).toISOString().slice(11, 19) }]
  })
}
