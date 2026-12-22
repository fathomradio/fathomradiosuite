// The decode column: what each signal said, one line at a time.

import type { Heard } from "./api.ts"

export type Signal = { id: number; mode: string; centerHz: number; widthHz: number; snrDb: number | null }

export type Row = {
  key: number
  /** The signal it came from. Null for a note from the program. */
  signal: number | null
  atMs: number
  hz: number | null
  snrDb: number | null
  mode: string
  text: string
  kind: "text" | "packet" | "repeat" | "note" | "sent"
  /** More text of the same line may come. */
  open: boolean
  /** The frame as it came. */
  octets?: number[]
}

export type Decodes = { signals: Signal[]; rows: Row[]; next: number }

export const EMPTY: Decodes = { signals: [], rows: [], next: 1 }

const MAX_ROWS = 500
/** A line this long ends at the next space, or anyway a little later. */
const LINE = 60
const LONGEST = 72
/** Text after a pause this long starts a new line. */
const PAUSE_MS = 10_000

function add(state: Decodes, row: Omit<Row, "key">): Decodes {
  return { ...state, rows: [...state.rows, { ...row, key: state.next }].slice(-MAX_ROWS), next: state.next + 1 }
}

const note = (state: Decodes, atMs: number, text: string) =>
  add(state, { signal: null, atMs, hz: null, snrDb: null, mode: "", text, kind: "note", open: false })

const close = (rows: Row[], signal?: number) =>
  rows.map((r) => (r.open && (signal === undefined || r.signal === signal) ? { ...r, open: false } : r))

export function hear(state: Decodes, heard: Heard, now = Date.now()): Decodes {
  switch (heard.type) {
    case "started":
      return { ...state, signals: [], rows: close(state.rows) }
    case "signal": {
      const signal = { id: heard.id, mode: heard.mode, centerHz: heard.center_hz, widthHz: heard.width_hz, snrDb: heard.snr_db }
      return { ...state, signals: [...state.signals.filter((s) => s.id !== heard.id), signal], rows: close(state.rows, heard.id) }
    }
    case "lost":
      return { ...state, signals: state.signals.filter((s) => s.id !== heard.id), rows: close(state.rows, heard.id) }
    case "text":
      return say(state, heard.id, heard.text, heard.at_ms)
    case "packet":
      return add(state, {
        signal: null, atMs: heard.at_ms, hz: null, snrDb: null, mode: "packet", text: heard.text,
        kind: heard.duplicate ? "repeat" : "packet", open: false, octets: heard.octets,
      })
    case "gap":
      return note({ ...state, rows: close(state.rows) }, now, `${heard.samples} samples of audio lost`)
    case "retuned":
      return note({ ...state, rows: close(state.rows) }, now, "The receiver was retuned")
    case "ended":
      return heard.why === null ? { ...state, signals: [], rows: close(state.rows) } : note({ ...state, signals: [], rows: close(state.rows) }, now, heard.why)
    default:
      return state
  }
}

function say(state: Decodes, id: number, text: string, atMs: number): Decodes {
  const signal = state.signals.find((s) => s.id === id)
  if (!signal) return state
  let next = state
  for (const ch of text) {
    const at = next.rows.findLastIndex((r) => r.open && r.signal === id)
    const row = at < 0 ? null : next.rows[at]!
    const long = row && (row.text.length >= LONGEST || (row.text.length >= LINE && ch === " "))
    if (ch === "\r" || ch === "\n" || long || (row && atMs - row.atMs > PAUSE_MS && row.text.endsWith(" "))) {
      if (row) next = { ...next, rows: close(next.rows, id) }
      if (ch === "\r" || ch === "\n" || ch === " ") continue
    }
    // Control characters are noise in every keyboard mode.
    if (ch < " " || ch === "\x7f") continue
    const open = next.rows.findLastIndex((r) => r.open && r.signal === id)
    if (open >= 0) {
      const rows = next.rows.slice()
      rows[open] = { ...rows[open]!, text: rows[open]!.text + ch }
      next = { ...next, rows }
    } else if (ch !== " ") {
      next = add(next, { signal: id, atMs, hz: signal.centerHz, snrDb: signal.snrDb, mode: signal.mode, text: ch, kind: "text", open: true })
    }
  }
  return next
}

/** What the operator sent, between what was heard. */
export const sent = (state: Decodes, atMs: number, hz: number, mode: string, text: string) =>
  add(state, { signal: null, atMs, hz, snrDb: null, mode, text, kind: "sent", open: false })

/** Whether a line calls anyone. */
export const isCq = (text: string) => /(^|[^A-Za-z0-9])cq([^A-Za-z0-9]|$)/i.test(text)

export const utcTime = (ms: number) => new Date(ms).toISOString().slice(11, 19)

/** One line to copy. */
export function rowLine(row: Row): string {
  const about = [utcTime(row.atMs), row.hz === null ? "" : `${Math.round(row.hz)} Hz`, row.snrDb === null ? "" : `${Math.round(row.snrDb)} dB`, row.kind === "sent" ? `${row.mode} sent` : row.mode]
  return [...about.filter(Boolean), row.text].join("  ")
}

export const rawHex = (octets: number[]) => octets.map((o) => o.toString(16).padStart(2, "0")).join(" ")
