// The stations on the band: one mark per decoder, named with the call it is
// sending, so the waterfall, the tuned-station pane and the keyboard all work
// from the same list.
import type { Channel, Spot } from "./types"

/** Calling CQ, asking whether the frequency is in use, or giving a report. */
export type Doing = "CQ" | "QRL?" | "5NN" | ""

/** The newest of these in the last 60 characters. */
export function doing(text: string): Doing {
  const last = [...text.slice(-60).matchAll(/(?<![A-Z0-9/])(CQ|TEST|QRL|5NN|599)(?![A-Z0-9/])/g)].at(-1)?.[1]
  return last === "CQ" || last === "TEST" ? "CQ" : last === "QRL" ? "QRL?" : last ? "5NN" : ""
}

export const DOING: Record<Doing, string> = { CQ: "calling CQ", "QRL?": "asks whether the frequency is in use", "5NN": "giving a report", "": "" }

export type StationMark = {
  id: number
  /** Audio (or IQ baseband) offset of the carrier. */
  offsetHz: number
  rfHz: number
  /** The call this carrier is sending, or "" if none was copied yet. */
  call: string
  /** A confirmed spot backs the call. */
  confirmed: boolean
  /** Calling CQ (or TEST), so this is a running station. */
  calling: boolean
  /** What it sent last that says how the frequency is used. */
  doing: Doing
  /** The end of its copy. */
  tail: string
  wpm: number
  snrDb: number
}

/** Spots of the same carrier sit this close in audio. */
const SAME_CARRIER_HZ = 40

/** Name each decoder by the call it sends, backed by spots where there are any. */
export function stationMarks(
  channels: Channel[],
  spots: Spot[],
  rfOf: (offsetHz: number) => number,
): StationMark[] {
  return channels
    .map((channel) => {
      const rfHz = rfOf(channel.frequencyHz)
      const near = spots
        .filter((spot) =>
          typeof spot.rfHz === "number" && Number.isFinite(spot.rfHz)
            ? Math.abs(spot.rfHz - rfHz) < SAME_CARRIER_HZ
            : Math.abs(spot.frequencyHz - channel.frequencyHz) < SAME_CARRIER_HZ,
        )
        .sort((a, b) => Number(b.confirmed ?? false) - Number(a.confirmed ?? false) || b.snrDb - a.snrDb)
      const best = near[0]
      // A fresh decode window can clip the end of a call (K6AXSS losing its last
      // letter). Go with the call heard most often from this carrier, the longer
      // one on a tie.
      const heard = new Map<string, number>()
      for (const call of [...channel.callsigns, ...near.map((s) => s.callsign)]) heard.set(call, (heard.get(call) ?? 0) + 1)
      const usual = [...heard.entries()].sort((a, b) => b[1] - a[1] || b[0].length - a[0].length)[0]?.[0] ?? ""
      const call = best?.confirmed ? best.callsign : usual
      return {
        id: channel.id,
        offsetHz: channel.frequencyHz,
        rfHz,
        call,
        confirmed: Boolean(best?.confirmed && best.callsign === call),
        calling: /\b(CQ|TEST)\b/.test(channel.text.slice(-60)),
        doing: doing(channel.text),
        tail: channel.text.trim().slice(-60).trim(),
        wpm: channel.wpm,
        snrDb: channel.snrDb,
      }
    })
    .sort((a, b) => a.rfHz - b.rfHz)
}

/** The station a tuning step lands on: the next one above (+1) or below (-1). */
export function nextStation(marks: StationMark[], fromRf: number, direction: 1 | -1): StationMark | null {
  // A station within a few hertz of where we are is the one we are on.
  const slack = 15
  if (direction > 0) return marks.find((mark) => mark.rfHz > fromRf + slack) ?? null
  for (let i = marks.length - 1; i >= 0; i -= 1) if (marks[i].rfHz < fromRf - slack) return marks[i]
  return null
}

/** The station nearest `rf`, if one is close enough to be the one meant. */
export function stationAt(marks: StationMark[], rf: number | null, within = 60): StationMark | null {
  if (rf === null || !Number.isFinite(rf)) return null
  let best: StationMark | null = null
  for (const mark of marks) {
    const gap = Math.abs(mark.rfHz - rf)
    if (gap <= within && (!best || gap < Math.abs(best.rfHz - rf))) best = mark
  }
  return best
}

export type CopySegment = { text: string; kind: "call" | "cue" | "report" | "plain" }

const CUES = new Set(["CQ", "DE", "TEST", "QRZ", "K", "KN", "SK", "TU", "BK", "<SK>", "<KN>"])

// Ordinary calls (K1AMXT, DL1AMXT, 5B4XG), a letter-digit country block
// (S50X), anniversary and year numbers (W100AMX, XM2026AMX), and Canadian
// special-event words (VX3AMXTEST).
export const CALL_SHAPE =
  /^(?:[A-Z]{1,2}[0-9][A-Z]{1,4}|[0-9][A-Z][0-9][A-Z]{1,4}|[ACDEHJPSTVZ][0-9]{2}[A-Z]{1,4}|(?:[A-Z]{1,2}|[0-9][A-Z])[0-9]{3,4}[A-Z]{1,4}|(?:C[F-KYZ]|V[A-GOXY]|X[J-O])[0-9][A-Z]{5,8})$/

/** The home call inside a portable call: K1AMXT from K1AMXT/4, DL/K1AMXT, or K1AMXT/P. */
export function baseCall(call: string): string {
  const upper = call.trim().toUpperCase()
  if (!upper.includes("/")) return upper
  const parts = upper.split("/").filter((part) => CALL_SHAPE.test(part))
  if (!parts.length) return upper.split("/")[0]
  return parts.reduce((best, part) => (part.length > best.length ? part : best))
}

/** A callsign shape, portable calls included: K1AMXT, K1AMXT/4, DL/K1AMXT. */
export function looksLikeCall(word: string): boolean {
  return CALL_SHAPE.test(baseCall(word))
}

/** Split copy into words worth colouring: calls, cue words, and reports. */
export function markCopy(text: string, calls: string[]): CopySegment[] {
  const wanted = new Set(calls.flatMap((call) => [call.toUpperCase(), baseCall(call)]))
  const out: CopySegment[] = []
  for (const piece of text.split(/(\s+)/)) {
    if (!piece) continue
    const word = piece.toUpperCase()
    const kind: CopySegment["kind"] = /^\s+$/.test(piece)
      ? "plain"
      : wanted.has(baseCall(word)) || wanted.has(word)
        ? "call"
        : CUES.has(word)
          ? "cue"
          : /^[1-5][1-9N][9N]$/.test(word) || /^5NN$/.test(word)
            ? "report"
            : "plain"
    const last = out[out.length - 1]
    if (last && last.kind === kind && kind === "plain") last.text += piece
    else out.push({ text: piece, kind })
  }
  return out
}

/**
 * The part of the spectrum a receiver actually fills. A 48 kHz sound card
 * carrying a 2.4 kHz filter is mostly empty, and showing all of it squeezes
 * every station into a sliver at the left. Returns null when the whole band
 * is in use or there is not enough to judge.
 */
export function occupiedBand(
  columns: ArrayLike<number>,
  bins: number,
  columnCount: number,
  binHz: number,
  freqMinHz: number,
  /** dBFS of byte 0 and 255 per column, or one pair for all. Bytes are 46 dB full scale without it. */
  ranges?: [number, number][],
): { lowHz: number; highHz: number } | null {
  if (bins < 16 || columnCount < 4) return null
  const rows = Math.min(columnCount, 120)
  // Mean level per bin, in dB.
  const mean = new Float32Array(bins)
  for (let t = columnCount - rows; t < columnCount; t += 1) {
    const range = ranges?.length ? ranges[ranges.length === 1 ? 0 : t - (columnCount - ranges.length)] ?? ranges[0] : [0, 46]
    const step = (range[1] - range[0]) / 255
    for (let b = 0; b < bins; b += 1) mean[b] += (range[0] + (columns[t * bins + b] ?? 0) * step) / rows
  }
  // Split the bins into a quiet group (the card's empty spectrum) and a loud
  // one (the receiver's passband) where the split is cleanest (Otsu). Plain
  // noise across the whole band has no clean split, so nothing is cut.
  const sorted = Float32Array.from(mean).sort()
  const n = sorted.length
  let total = 0
  for (const v of sorted) total += v
  let below = 0
  let best = -1
  let threshold = Infinity
  let gap = 0
  for (let k = 1; k < n; k += 1) {
    below += sorted[k - 1]
    const m0 = below / k
    const m1 = (total - below) / (n - k)
    const between = k * (n - k) * (m1 - m0) * (m1 - m0)
    if (between > best) {
      best = between
      threshold = (sorted[k - 1] + sorted[k]) / 2
      gap = m1 - m0
    }
  }
  if (gap < 6) return null
  const FILLED_DB = threshold
  let low = -1
  let high = -1
  let filled = 0
  for (let b = 0; b < bins; b += 1) {
    if (mean[b] < FILLED_DB) continue
    filled += 1
    if (low < 0) low = b
    high = b
  }
  if (low < 0 || filled < bins * 0.03 || filled > bins * 0.9) return null
  // A passband is filled from edge to edge; scattered loud stations are not.
  if (filled < (high - low + 1) * 0.6) return null
  const fullHz = bins * binHz
  const lowHz = freqMinHz + low * binHz
  const highHz = freqMinHz + (high + 1) * binHz
  if (highHz - lowHz > fullHz * 0.8) return null
  // Round outward to 250 Hz so the view does not twitch with every fade.
  const step = 250
  return {
    lowHz: Math.max(freqMinHz, Math.floor(lowHz / step) * step - step),
    highHz: Math.min(freqMinHz + fullHz, Math.ceil(highHz / step) * step + step),
  }
}

/** Label rows above the waterfall. */
export const LABEL_ROWS = 3

/** Speed and strength, for a label. */
export const labelDetail = (mark: Pick<StationMark, "wpm" | "snrDb">): string => `${mark.wpm.toFixed(0)} WPM ${mark.snrDb.toFixed(0)} dB`

/** About how wide a station label is, px: 11 px monospace text plus padding and border. */
export function labelWidthPx(mark: Pick<StationMark, "call" | "doing">, star = false, detail = ""): number {
  const chars = (mark.call || "?").length + (detail ? detail.length + 1 : 0) + (mark.doing ? mark.doing.length + 1 : 0) + (star ? 2 : 0)
  return chars * 6.7 + 16
}

/**
 * Place station labels in up to `rows` rows so none overlap. The followed
 * station is placed first, then the others from the strongest down; a label
 * with no room in any row is left out.
 */
export function placeStationLabels<M extends Pick<StationMark, "id" | "call" | "doing" | "snrDb">>(
  items: { mark: M; left: number; star?: boolean; detail?: string }[],
  widthPx: number,
  focusId: number | null = null,
  rows = LABEL_ROWS,
): { mark: M; left: number; row: number; detail: string }[] {
  const gap = 4
  const taken: [number, number][][] = Array.from({ length: rows }, () => [])
  const order = [...items].sort((a, b) => {
    if (a.mark.id === focusId) return -1
    if (b.mark.id === focusId) return 1
    return b.mark.snrDb - a.mark.snrDb
  })
  const out: { mark: M; left: number; row: number; detail: string }[] = []
  for (const item of order) {
    const center = item.left * widthPx
    const half = labelWidthPx(item.mark, item.star, item.detail) / 2
    const span: [number, number] = [center - half - gap / 2, center + half + gap / 2]
    const row = taken.findIndex((used) => used.every(([a, b]) => span[1] <= a || span[0] >= b))
    if (row < 0) continue
    taken[row].push(span)
    out.push({ mark: item.mark, left: item.left, row, detail: item.detail ?? "" })
  }
  return out.sort((a, b) => a.left - b.left)
}
