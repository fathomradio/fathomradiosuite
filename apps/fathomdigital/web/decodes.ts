// The decode column: what each signal said, one line at a time.

import type { Heard, How, Message } from "./api.ts"

export type Signal = { id: number; mode: string; centerHz: number; widthHz: number; snrDb: number | null }

/** A mode that an RSID announced, which ended at `sinceMs`. */
export type Offer = { mode: string; centerHz: number; reverse: boolean; sinceMs: number }

export type Row = {
  key: number
  /** The signal it came from. Null for a note from the program. */
  signal: number | null
  atMs: number
  hz: number | null
  snrDb: number | null
  mode: string
  text: string
  kind: "text" | "packet" | "repeat" | "note" | "sent" | "announced"
  /** For an announcement: what to read, or null when it is not read here. */
  offer?: Offer | null
  /** More text of the same line may come. */
  open: boolean
  /** What stood here when a long line was broken for the window. Absent where the sender ended the line. */
  broken?: string
  /** The frame as it came. */
  octets?: number[]
  /** The kind and speed that read the frame. */
  read?: string
  /** The satellite that was followed then. */
  from?: string
  /** Read from a recording, which does not say when it was made. */
  played?: boolean
  /** How much later than usual a message of a period started, in seconds. */
  dtS?: number
  /** How much its frequency rose from start to end, in hertz. */
  driftHz?: number
  /** How a message of a period was read. */
  how?: How
  /** A NAVTEX message. */
  message?: number
  /** Where on the air it was read, when the radio's dial is known. */
  radioHz?: number
  /** What is known about a NAVTEX message, a page, an ALE call or telemetry. */
  title?: string
}

/** The last period that was read. */
export type Period = { startMs: number; count: number; /** Null when too few were read to say. */ dtS: number | null }

export type Decodes = { signals: Signal[]; rows: Row[]; next: number; period: Period | null; /** Starts of the last periods that were read. */ heard: number[] }

export const EMPTY: Decodes = { signals: [], rows: [], next: 1, period: null, heard: [] }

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

type Packet = Extract<Heard, { type: "packet" }> & Pick<Row, "read" | "from" | "played">

export function hear(state: Decodes, heard: Heard | Navtex | Packet, now = Date.now()): Decodes {
  switch (heard.type) {
    case "started":
      return { ...state, signals: [], rows: close(state.rows), period: null, heard: [] }
    case "period":
      return heard.left_out
        ? note(state, heard.start_ms, "This period was left out, because this computer is too slow. Choose a faster decoder in Settings, under Decoding")
        : periodOf(state, heard)
    case "signal": {
      const signal = { id: heard.id, mode: heard.mode, centerHz: heard.center_hz, widthHz: heard.width_hz, snrDb: heard.snr_db }
      return { ...state, signals: [...state.signals.filter((s) => s.id !== heard.id), signal], rows: close(state.rows, heard.id) }
    }
    case "lost":
      return { ...state, signals: state.signals.filter((s) => s.id !== heard.id), rows: close(state.rows, heard.id) }
    case "text":
      return say(state, heard.id, heard.text, heard.at_ms)
    case "announced": {
      const offer = heard.mode === null ? null : { mode: heard.mode, centerHz: Math.round(heard.center_hz), reverse: heard.reversed, sinceMs: heard.at_ms }
      return add(state, {
        signal: null, atMs: heard.at_ms, hz: heard.center_hz, snrDb: null, mode: "RSID", kind: "announced", open: false, offer,
        text: `${heard.name}${heard.reversed ? ", reversed" : ""}${offer ? "" : ", which cannot be decoded here"}`,
      })
    }
    case "packet":
      return add(state, {
        signal: null, atMs: heard.at_ms, hz: null, snrDb: null, mode: "packet", text: heard.text,
        kind: heard.duplicate ? "repeat" : "packet", open: false, octets: heard.octets,
        ...("read" in heard && { read: heard.read, from: heard.from, played: heard.played }),
      })
    case "navtex":
      return messageOf(state, heard)
    case "page":
      return add(state, { signal: null, atMs: heard.at_ms, hz: null, snrDb: null, mode: heard.mode, text: heard.text, title: heard.title, kind: "text", open: false })
    case "no_packets":
      return note(state, heard.at_ms, `There is data at ${heard.baud} baud here, but no packet could be decoded. It may be telemetry of another kind, or too weak`)
    case "too_slow":
      return note(state, now, `This mode needs at least ${heard.least_hz} samples a second, and the source has ${heard.rate_hz}. Most sound cards can do 48000`)
    case "gap":
      return note({ ...state, rows: close(state.rows) }, now, `${heard.samples} samples of audio lost`)
    case "retuned":
      return note({ ...state, rows: close(state.rows) }, now, "The receiver was retuned")
    case "away":
      return note({ ...state, signals: [], rows: close(state.rows) }, now, `The audio input stopped: ${heard.why}. FathomDigital waits for it`)
    case "ended":
      return heard.why === null ? { ...state, signals: [], rows: close(state.rows) } : note({ ...state, signals: [], rows: close(state.rows) }, now, heard.why)
    default:
      return state
  }
}

type Navtex = Extract<Heard, { type: "navtex" }> & { radioHz?: number }

/** Puts a message in, or the longer copy in its place. */
function messageOf(state: Decodes, heard: Navtex): Decodes {
  const row: Omit<Row, "key"> = {
    signal: 0, atMs: heard.started_ms, hz: null, snrDb: null, mode: "navtex", text: heard.text, message: heard.message, title: heard.title,
    kind: heard.repeat ? "repeat" : "text", open: heard.state === "receiving",
  }
  // Numbers start over with the receiver, and times do not.
  const at = state.rows.findLastIndex((r) => r.message === heard.message && r.atMs === heard.started_ms)
  return at < 0 ? add(state, { ...row, ...(heard.radioHz !== undefined && { radioHz: heard.radioHz }) })
    // The radio may have been moved since, and the message began where it was.
    : { ...state, rows: state.rows.map((r, n) => (n === at ? { ...row, key: r.key, ...(r.radioHz !== undefined && { radioHz: r.radioHz }) } : r)) }
}

function periodOf(state: Decodes, heard: Extract<Heard, { type: "period" }>): Decodes {
  const { mode, start_ms: atMs, width_hz: widthHz, messages } = heard
  const middle = (hz: number) => hz + widthHz / 2
  const late = messages.map((m) => m.dt_s).sort((a, b) => a - b)
  const row = (m: Message, key: number): Row => ({
    key, signal: m.id, atMs, hz: m.freq_hz, snrDb: m.snr_db, dtS: m.dt_s, mode, text: m.text, kind: "text", open: false, ...(m.drift_hz !== undefined && { driftHz: m.drift_hz }),
    how: { quality: m.quality, early: m.early, subtracted: m.subtracted, guessed: m.guessed, focused: m.focused, assumed: m.assumed, combined: m.combined },
  })
  // What was told early stays where it is. The rest goes under it, above what was sent since.
  const ofPeriod = (r: Row) => r.atMs === atMs && r.dtS !== undefined
  const known = new Set(state.rows.filter(ofPeriod).map((r) => r.signal))
  const rows = state.rows.map((r) => {
    const again = ofPeriod(r) ? messages.find((m) => m.id === r.signal) : undefined
    return again ? row(again, r.key) : r
  })
  const fresh = messages.filter((m) => !known.has(m.id)).map((m, n) => row(m, state.next + n))
  const last = rows.findLastIndex(ofPeriod)
  rows.splice(last < 0 ? rows.length : last + 1, 0, ...fresh)
  return {
    signals: messages.map((m) => ({ id: m.id, mode, centerHz: middle(m.freq_hz), widthHz, snrDb: m.snr_db })),
    rows: rows.slice(-MAX_ROWS),
    next: state.next + fresh.length,
    // A first look does not say what is clear.
    ...(heard.early ? { heard: state.heard, period: state.period } : {
    heard: [...state.heard, atMs].slice(-2),
    period: { startMs: atMs, count: messages.length, dtS: late.length < 3 ? null : late[late.length >> 1]! },
    }),
  }
}

/** Rows of signals that are gone, and of periods before the last two, taken away. Open lines and notes of signals still here stay. */
export function withoutOld(state: Decodes, periodMs: number | null): Decodes {
  const here = new Set(state.signals.map((s) => s.id))
  const since = periodMs === null ? null : (state.period?.startMs ?? 0) - periodMs
  return { ...state, rows: state.rows.filter((r) => r.open || (since === null ? r.signal !== null && here.has(r.signal) : r.atMs >= since)) }
}

/** One letter for each thing worth knowing about how a message was read, and the same in words. */
export function howText(how: How): { marks: string; words: string } {
  const all: [boolean, string, string][] = [
    [how.early, "E", "Decoded before the end of the period"],
    [how.subtracted, "S", "Decoded after stronger signals were removed"],
    [how.focused, "F", "Decoded by a closer look at your audio frequency"],
    [how.combined, "C", "Decoded by combining an earlier period with the same message"],
    [how.assumed, "K", "Decoded with help from what is known of this contact, so part of it is assumed"],
    [how.guessed, "G", "Weak decode. Check that it makes sense"],
  ]
  const said = all.filter(([is]) => is)
  return {
    marks: said.map(([, mark]) => mark).join(""),
    words: [`Clarity ${Math.round(100 * how.quality)} of 100`, ...said.map(([, , words]) => words)].join(". "),
  }
}

/** Whether `lowHz` to `highHz` was used in the last even and odd period that was read. Null when none was. */
export function slotsAt(state: Decodes, periodMs: number, lowHz: number, highHz: number): { even: boolean | null; odd: boolean | null } {
  const last = state.period?.startMs
  const used = (odd: boolean) => {
    if (last === undefined) return null
    const start = (last / periodMs) % 2 === (odd ? 1 : 0) ? last : last - periodMs
    if (start < last && !state.heard.includes(start)) return null
    const width = highHz - lowHz
    return state.rows.some((r) => r.kind === "text" && r.dtS !== undefined && r.atMs === start && r.hz! < highHz && r.hz! + width > lowHz)
  }
  return { even: used(false), odd: used(true) }
}

/** What `slotsAt` found, in words. */
export function slotsText({ even, odd }: { even: boolean | null; odd: boolean | null }): string {
  if (even === null && odd === null) return ""
  if (even === false && odd === false) return "Free in even and odd periods"
  if (even && odd) return "In use in even and odd periods"
  const word = (used: boolean | null) => (used === null ? "not heard yet" : used ? "in use" : "clear")
  return `Even periods ${word(even)}, odd ${word(odd)}`
}

/** Seconds the clock seems to be wrong by, once that costs messages. */
export const clockOff = (period: Period | null) => (period?.dtS != null && Math.abs(period.dtS) >= 0.8 ? period.dtS : null)

export const signed = (value: number, digits = 0) => (value < 0 ? "\u2212" : "+") + Math.abs(value).toFixed(digits)

function say(state: Decodes, id: number, text: string, atMs: number): Decodes {
  const signal = state.signals.find((s) => s.id === id)
  if (!signal) return state
  let next = state
  for (const ch of text) {
    const at = next.rows.findLastIndex((r) => r.open && r.signal === id)
    const row = at < 0 ? null : next.rows[at]!
    const long = row && (row.text.length >= LONGEST || (row.text.length >= LINE && ch === " "))
    if (ch === "\r" || ch === "\n" || long || (row && atMs - row.atMs > PAUSE_MS && row.text.endsWith(" "))) {
      if (row) {
        // After a pause it is as likely a new line, so only a long one counts as broken.
        const broken = ch === "\r" || ch === "\n" || !long ? undefined : row.text.endsWith(" ") || ch === " " ? " " : ""
        next = { ...next, rows: close(next.rows, id).map((r) => (broken !== undefined && r.key === row.key ? { ...r, broken } : r)) }
      }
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
/** `518.0 kHz` */
export const khz = (hz: number) => `${(hz / 1000).toFixed(1)} kHz`

export function rowLine(row: Row): string {
  const about = [utcTime(row.atMs), row.radioHz === undefined ? "" : khz(row.radioHz), row.hz === null ? "" : `${Math.round(row.hz)} Hz`, row.snrDb === null ? "" : `${Math.round(row.snrDb)} dB`, row.dtS === undefined ? "" : `${row.dtS.toFixed(1)} s`, row.driftHz === undefined ? "" : `${row.driftHz.toFixed(1)} Hz drift`, row.kind === "sent" ? `${row.mode} sent` : row.mode]
  return [...about.filter(Boolean), row.title ? `${row.title}\n${row.text}` : row.text].join("  ")
}

/** What is known about a frame: `2026-04-04 12:00:00 UTC, FSK 9600, 88 bytes, while N0CALL-1 was followed` */
export function frameAbout(row: Row): string {
  const when = new Date(row.atMs).toISOString()
  const size = row.octets?.length ?? 0
  return [row.played ? "From a recording" : `${when.slice(0, 10)} ${when.slice(11, 19)} UTC`, row.read, size === 1 ? "1 byte" : `${size} bytes`, row.from && `while ${row.from} was followed`].filter(Boolean).join(", ")
}

export const rawHex = (octets: number[]) => octets.map((o) => o.toString(16).padStart(2, "0")).join(" ")
