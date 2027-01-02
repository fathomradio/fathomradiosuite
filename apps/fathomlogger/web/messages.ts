// Function-key messages. The page keeps the operator's message sets and fills
// in the entry line; the window hands the result to the station, which relays
// it to the app that sends for the station owner. The logger keys nothing.

export type MessageKind = "cw" | "voice" | "digital"

/** One function key. For CW and digital modes `text` is a template. For voice it names recordings, with fields between them. */
export type MessageKey = { key: string; label: string; text: string }

export type MessageSet = {
  keys: MessageKey[]
  /** The same keys while contest mode answers the CQ of others. */
  search: MessageKey[]
  /** CW speed to ask for, or null to leave the sender's own. */
  wpm: number | null
  /** Send 9 as N and 0 as T in the report and exchange: `5NN`, `T01`. */
  cut: boolean
  /** A message on the air follows the call while it is typed. */
  follow: boolean
}

export type Messages = { cw: MessageSet; voice: MessageSet; digital: MessageSet }

export const MESSAGES_KEY = "fathomlogger.messages"

/** The keys that carry messages. */
export const MESSAGE_KEYS = ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8"] as const

const keys = (pairs: [string, string][]): MessageKey[] => pairs.map(([label, text], i) => ({ key: MESSAGE_KEYS[i], label, text }))

export const DEFAULT_MESSAGES: Messages = {
  cw: {
    wpm: null,
    cut: true,
    follow: false,
    keys: keys([
      ["CQ", "CQ TEST {MYCALL} {MYCALL} TEST"],
      ["Exch", "{CALL} {RST} {EXCH}"],
      ["TU", "TU {MYCALL}"],
      ["My call", "{MYCALL}"],
      ["Their call", "{CALL}"],
      ["Repeat", "{RST} {EXCH} {EXCH}"],
      ["?", "?"],
      ["AGN", "AGN"],
    ]),
    search: keys([
      ["QRL?", "QRL?"],
      ["Exch", "{RST} {EXCH}"],
      ["TU", "TU"],
      ["My call", "{MYCALL}"],
      ["Their call", "{CALL}"],
      ["Repeat", "{RST} {EXCH} {EXCH}"],
      ["?", "?"],
      ["AGN", "AGN"],
    ]),
  },
  voice: {
    wpm: null,
    cut: false,
    follow: false,
    keys: keys([
      ["CQ", "cq"],
      ["Exch", "exchange"],
      ["TU", "tu"],
      ["My call", "mycall"],
      ["F5", "f5"],
      ["F6", "f6"],
      ["Again", "again"],
      ["AGN", "agn"],
    ]),
    search: keys([
      ["F1", ""],
      ["Exch", "exchange"],
      ["TU", "tu"],
      ["My call", "mycall"],
      ["F5", "f5"],
      ["F6", "f6"],
      ["Again", "again"],
      ["AGN", "agn"],
    ]),
  },
  // Calls and exchanges go out twice, since a teleprinter text has no error correction.
  digital: {
    wpm: null,
    cut: false,
    follow: false,
    keys: keys([
      ["CQ", "CQ TEST {MYCALL} {MYCALL} CQ"],
      ["Exch", "{CALL} {RST} {EXCH} {EXCH} {CALL}"],
      ["TU", "TU {MYCALL} CQ"],
      ["My call", "{MYCALL} {MYCALL}"],
      ["Their call", "{CALL} {CALL}"],
      ["Repeat", "{EXCH} {EXCH} {EXCH}"],
      ["?", "QRZ? {MYCALL}"],
      ["AGN", "AGN AGN"],
    ]),
    search: keys([
      ["DE", "{CALL} DE {MYCALL}"],
      ["Exch", "{CALL} {RST} {EXCH} {EXCH}"],
      ["TU", "TU {MYCALL}"],
      ["My call", "{MYCALL} {MYCALL}"],
      ["Their call", "{CALL} {CALL}"],
      ["Repeat", "{EXCH} {EXCH} {EXCH}"],
      ["?", "?"],
      ["AGN", "AGN AGN"],
    ]),
  },
}

/** Modes that carry any text, as in a teleprinter. FT8 and its like are sent from FathomDigital's own window. */
const KEYBOARD = /^(RTTYR?|Q?PSK\d*|MFSK\d*|OLIVIA|CONTESTIA?|MT63|DOMINO\w*|THOR\w*|HELL)$/

/** The message set a mode uses, or none for a mode whose messages have a fixed form. */
export function messageKindFor(mode: string): MessageKind | null {
  const m = mode.trim().toUpperCase()
  if (m === "CW") return "cw"
  if (["SSB", "USB", "LSB", "AM", "FM", "DIGITALVOICE"].includes(m)) return "voice"
  if (KEYBOARD.test(m)) return "digital"
  return null
}

/** The mode that a digital message is meant for. A radio may have RTTY under two names. */
export const sentMode = (mode: string) => mode.trim().toUpperCase().replace(/^RTTYR$/, "RTTY")

/** What each set is called. */
export const KIND_NAMES: Record<MessageKind, string> = { cw: "CW", voice: "Voice", digital: "Digital" }

/** In a practice the made-up stations answer the text of the CW messages in every mode, so a recording is never asked for. */
export const practiceMessages = (messages: Messages, mode: string): MessageSet =>
  messageKindFor(mode) === "cw" ? messages.cw : { ...messages.cw, cut: false }

type Store = Pick<Storage, "getItem" | "setItem">

function readSet(saved: unknown, fallback: MessageSet): MessageSet {
  const s = saved as Partial<MessageSet> | null
  if (!s || !Array.isArray(s.keys)) return fallback
  const over = (saved: unknown, usual: MessageKey[]) => {
    const byKey = new Map((Array.isArray(saved) ? (saved as unknown[]) : [])
      .filter((k): k is MessageKey => {
        const x = k as MessageKey | null
        return !!x && typeof x.key === "string" && typeof x.label === "string" && typeof x.text === "string"
      })
      .map((k) => [k.key, k]))
    return usual.map((k) => byKey.get(k.key) ?? k)
  }
  const wpm = Number.isInteger(s.wpm) && s.wpm! >= 5 && s.wpm! <= 60 ? s.wpm! : null
  return {
    wpm,
    cut: typeof s.cut === "boolean" ? s.cut : fallback.cut,
    follow: s.follow === true,
    keys: over(s.keys, fallback.keys),
    search: over(s.search, fallback.search),
  }
}

/** The saved sets, with defaults for anything missing or unreadable. */
export function readMessages(store: Store): Messages {
  try {
    const saved = JSON.parse(store.getItem(MESSAGES_KEY) ?? "null") as Partial<Messages> | null
    return { cw: readSet(saved?.cw, DEFAULT_MESSAGES.cw), voice: readSet(saved?.voice, DEFAULT_MESSAGES.voice), digital: readSet(saved?.digital, DEFAULT_MESSAGES.digital) }
  } catch {
    return DEFAULT_MESSAGES
  }
}

export function saveMessages(store: Store, messages: Messages): void {
  store.setItem(MESSAGES_KEY, JSON.stringify(messages))
}

/** Cut numbers: 9 as N and 0 as T. */
export function cutNumbers(text: string): string {
  return text.replace(/9/g, "N").replace(/0/g, "T")
}

export type Filled = { text: string } | { problem: string }

/**
 * Fill a CW or digital template from the entry line: `{MYCALL}`, `{CALL}`, `{RST}` (the
 * sent report) and `{EXCH}` (the sent exchange). A blank value or an unknown
 * name is refused, so a message never goes out with a hole in it.
 */
export function fillMessage(
  template: string,
  values: { myCall: string; call: string; rst: string; exch: string },
  cut: boolean,
): Filled {
  const fields: Record<string, [string, string]> = {
    MYCALL: [values.myCall, "Set your callsign in Settings first"],
    CALL: [values.call, "Type a call first"],
    RST: [cut ? cutNumbers(values.rst) : values.rst, "Fill in the sent report first"],
    EXCH: [cut ? cutNumbers(values.exch) : values.exch, "Fill in the exchange sent first"],
  }
  let problem: string | null = null
  const text = template.replace(/\{([^}]*)\}/g, (_, name: string) => {
    const field = fields[name.trim().toUpperCase()]
    if (!field) {
      problem ??= `{${name}} is not a message field; use {MYCALL}, {CALL}, {RST} or {EXCH}`
      return ""
    }
    if (!field[0].trim()) problem ??= field[1]
    return field[0].trim()
  })
  if (problem) return { problem }
  const filled = text.toUpperCase().replace(/\s+/g, " ").trim()
  return filled ? { text: filled } : { problem: "The message is empty" }
}

/** The next CW speed up or down, from what the sender uses when none was set. */
export const nextSpeed = (wpm: number | null, step: number) => Math.min(60, Math.max(5, (wpm ?? 24) + step))

/** The most recordings and characters that the sender joins to one message. */
const MOST_PARTS = 32
const MOST_TEXT = 200

/** The recording that says one character: `n7`, `k` or `slash`. */
const spoken = (c: string) => (/[0-9]/.test(c) ? `n${c}` : /[a-z]/.test(c) ? c : c === "/" ? "slash" : null)

/**
 * The recordings of a phone message: names of recordings with fields between
 * them, such as `exchange {EXCH}`. A field is said from a recording of its
 * own, such as `ma`, and otherwise character by character. `own` lists what
 * the operator recorded. Nothing is asked for while one is missing.
 */
export function fillVoice(
  template: string,
  values: { myCall: string; call: string; rst: string; exch: string },
  own: readonly string[],
  nameOf: (recording: string) => string,
): { text: string; parts: number } | { problem: string } {
  const parts: string[] = []
  for (const word of template.trim().split(/\s+/).filter(Boolean)) {
    if (!word.startsWith("{")) {
      if (!/^[\w-]{1,32}$/.test(word)) return { problem: `${word} is not the name of a recording` }
      parts.push(nameOf(word))
      continue
    }
    const filled = fillMessage(word, values, false)
    if ("problem" in filled) return filled
    for (const said of filled.text.toLowerCase().split(" ")) {
      if (said.length > 1 && own.includes(said)) {
        parts.push(nameOf(said))
        continue
      }
      for (const c of said) {
        const name = spoken(c)
        if (!name) return { problem: `No recording can say “${c}”` }
        if (!own.includes(name)) return { problem: `Record “${name}” first, in Voice recording under Tools` }
        parts.push(nameOf(name))
      }
    }
  }
  const text = parts.join("+")
  if (!text) return { problem: "The message is empty" }
  if (parts.length > MOST_PARTS || text.length > MOST_TEXT) return { problem: "That is too long for one message. Record some of it in one piece" }
  return { text, parts: parts.length }
}

/** The recordings that these keys need, in the order to make them. */
export function recordingsOf(keys: readonly MessageKey[]): string[] {
  const words = keys.flatMap((k) => k.text.trim().split(/\s+/))
  const names = words.filter((w) => /^[\w-]{1,32}$/.test(w))
  const fields = words.join(" ").toUpperCase()
  const calls = /\{(MY)?CALL\}/.test(fields)
  const numbers = calls || /\{(EXCH|RST)\}/.test(fields)
  return [...new Set([
    ...names,
    ...(numbers ? [..."0123456789"].map((n) => `n${n}`) : []),
    ...(calls || fields.includes("{EXCH}") ? [..."abcdefghijklmnopqrstuvwxyz"] : []),
    ...(calls ? ["slash"] : []),
  ])]
}

/** `F1 CQ · F2 Exch · …` for the keys that have a message. */
export function keyStrip(keys: MessageKey[]): string {
  return keys
    .filter((k) => k.text.trim())
    .map((k) => (k.label === k.key ? k.key : `${k.key} ${k.label}`))
    .join(" · ")
}
