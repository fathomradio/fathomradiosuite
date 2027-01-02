// The Send panel's settings and texts. Sending itself is done by the desktop
// shell or the listener, through the station owner. Nothing here can key a radio by itself.

export const SEND_KEY = "fathom.send"

export type SendSettings = {
  /** Sound card output that feeds the radio. Empty is the system's own. */
  output: string
  /** Serial port whose control line closes the radio's key. Empty sends a tone. */
  keyPort: string
  keyLine: "dtr" | "rts"
  charWpm: number
  /** Overall speed, never above charWpm. */
  overallWpm: number
  pitchHz: number
  /** Peak of the tone, 0.01 to 1. */
  level: number
  leadMs: number
  tailMs: number
  maxKeyS: number
  /** One text for each of F1 to F6. */
  memories: string[]
}

/** What the shell's `send_status` returns. */
export type SendStatus = {
  open: boolean
  armed: boolean
  connected: boolean
  station: string
  sending: string | null
  waiting: number
  lines: string[]
}

export const SEND_LIMITS = {
  charWpm: [5, 60], overallWpm: [3, 60], pitchHz: [300, 2500], level: [0.01, 1],
  leadMs: [0, 2000], tailMs: [0, 2000], maxKeyS: [1, 600],
} as const

export const NEW_SEND: SendSettings = {
  output: "", keyPort: "", keyLine: "dtr", charWpm: 20, overallWpm: 20, pitchHz: 600, level: 0.5, leadMs: 100, tailMs: 150, maxKeyS: 60,
  memories: ["CQ CQ DE {MYCALL} {MYCALL} K", "{CALL} DE {MYCALL}", "{CALL} UR RST 599 599", "73 TU <SK>", "", ""],
}

/** Saved settings, with anything damaged or out of range put right. */
export function readSend(text: string | null): SendSettings {
  let raw: Record<string, unknown> = {}
  try {
    const parsed: unknown = JSON.parse(text ?? "{}")
    if (parsed && typeof parsed === "object") raw = parsed as Record<string, unknown>
  } catch {
    // Start over.
  }
  const number = (key: keyof typeof SEND_LIMITS) => {
    const value = raw[key]
    const [low, high] = SEND_LIMITS[key]
    return typeof value === "number" && Number.isFinite(value) ? Math.min(high, Math.max(low, value)) : NEW_SEND[key]
  }
  const memories = Array.isArray(raw.memories) ? (raw.memories as unknown[]) : NEW_SEND.memories
  const charWpm = number("charWpm")
  return {
    output: typeof raw.output === "string" ? raw.output : "",
    keyPort: typeof raw.keyPort === "string" ? raw.keyPort : "",
    keyLine: raw.keyLine === "rts" ? "rts" : "dtr",
    charWpm,
    overallWpm: Math.min(charWpm, number("overallWpm")),
    pitchHz: number("pitchHz"),
    level: number("level"),
    leadMs: number("leadMs"),
    tailMs: number("tailMs"),
    maxKeyS: number("maxKeyS"),
    memories: NEW_SEND.memories.map((_, i) => (typeof memories[i] === "string" ? (memories[i] as string).slice(0, 200) : "")),
  }
}

/** A memory with the calls filled in, or why it cannot be sent. */
export function fillMemory(text: string, call: string, myCall: string): { text: string } | { error: string } {
  if (text.includes("{MYCALL}") && !myCall) return { error: "Enter your callsign in Settings, Station first." }
  if (text.includes("{CALL}") && !call) return { error: "Select a station with a call first." }
  const filled = text.replaceAll("{MYCALL}", myCall).replaceAll("{CALL}", call).trim()
  const wrong = /\{[^}]*\}?/.exec(filled)
  if (wrong) return { error: `${wrong[0]} is not a field. Use {CALL} or {MYCALL}.` }
  return filled ? { text: filled } : { error: "This memory is empty." }
}

/** Why the radio's mode would not put CW on the air, or null. `keyed` is for a radio keyed at its key jack. */
export function modeProblem(mode: string | null | undefined, keyed = false): string | null {
  if (keyed) return !mode || /^CW/i.test(mode) ? null : `The radio is on ${mode}. Its key works in CW.`
  if (!mode || /USB|^PKT-?U|^DATA-?U/i.test(mode)) return null
  return `The radio is on ${mode}. The tone needs USB with the sound card as its audio input.`
}
