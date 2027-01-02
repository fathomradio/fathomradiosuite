// Contest helpers: what has been worked, which spots are dupes, and which
// would be a new multiplier. The log comes from an ADIF or Cabrillo file, from
// a logger's UDP contact broadcasts (desktop app), or from marking calls by hand.

import { bandOfKhz } from "./spots-view.ts"
import { baseCall, looksLikeCall } from "./stations.ts"
import { lookupEntity, wpxPrefix, type CtyDat } from "./cty.ts"

export type Contact = { call: string; band: string }

/** How the contest counts multipliers. */
export type MultRule = "none" | "dxcc-band" | "zone-band" | "cqww" | "wpx"
/** Same call on another band: a new QSO, or a dupe for the whole contest. */
export type DupeRule = "band" | "contest"

export type ContestPrefs = { mults: MultRule; dupes: DupeRule }
export const DEFAULT_CONTEST: ContestPrefs = { mults: "none", dupes: "band" }

export type SpotStatus = "dupe" | "mult" | "new" | "unconfirmed" | "unknown"

export type ContestState = {
  /** `CALL|band`, and `CALL|*` for any band. Home calls, so K1AMXT/4 dupes K1AMXT. */
  worked: Set<string>
  /** Multiplier keys already in the log: `D:K|20`, `Z:5|20`, `P:K1`. */
  mults: Set<string>
}

const MULT_KEYS = (rule: MultRule, call: string, band: string, cty: CtyDat | null): string[] | null => {
  if (rule === "none") return []
  if (rule === "wpx") {
    const prefix = wpxPrefix(call)
    return prefix ? [`P:${prefix}`] : null
  }
  if (!cty) return null
  const entity = lookupEntity(cty, call)
  if (!entity) return null
  const country = `D:${entity.prefix}|${band}`
  const zone = `Z:${entity.cq}|${band}`
  if (rule === "dxcc-band") return [country]
  if (rule === "zone-band") return [zone]
  return [country, zone]
}

export function buildContest(log: Contact[], rule: MultRule, cty: CtyDat | null): ContestState {
  const worked = new Set<string>()
  const mults = new Set<string>()
  for (const qso of log) {
    const home = baseCall(qso.call)
    worked.add(`${home}|${qso.band}`)
    worked.add(`${home}|*`)
    for (const key of MULT_KEYS(rule, qso.call, qso.band, cty) ?? []) mults.add(key)
  }
  return { worked, mults }
}

/**
 * Dupe: the call is in the log on this band (or anywhere, for a once-per-
 * contest dupe rule). Mult: working it would add a multiplier. New: a
 * needed QSO with no new multiplier. Unknown: the band or country can't be
 * told (outside the bands, or not in cty.dat).
 */
export function spotStatus(
  spot: { callsign: string; frequencyKhz: number },
  state: ContestState,
  prefs: ContestPrefs,
  cty: CtyDat | null,
): SpotStatus {
  const band = bandOfKhz(spot.frequencyKhz)
  if (!band || !spot.callsign) return "unknown"
  const home = baseCall(spot.callsign)
  if (state.worked.has(`${home}|${prefs.dupes === "contest" ? "*" : band}`)) return "dupe"
  const keys = MULT_KEYS(prefs.mults, spot.callsign, band, cty)
  if (keys === null) return "unknown"
  return keys.some((key) => !state.mults.has(key)) ? "mult" : "new"
}

/**
 * A logger's SKIMMER/STATUS code, which wins over Fathom's own guess for a call
 * on the band the logger meant. NEWCTY and BNDCTY (a new country) show as a
 * multiplier; NOTCFM is worked but not confirmed.
 */
export function loggerStatus(
  spot: { callsign: string; frequencyKhz: number },
  marks: { call: string; khz: number; code: string }[],
): SpotStatus | null {
  const home = baseCall(spot.callsign)
  const band = bandOfKhz(spot.frequencyKhz)
  if (!home || !band) return null
  for (let n = marks.length - 1; n >= 0; n -= 1) {
    const mark = marks[n]
    if (baseCall(mark.call) !== home || bandOfKhz(mark.khz) !== band) continue
    if (mark.code === "DUPE") return "dupe"
    if (mark.code === "NEWCTY" || mark.code === "BNDCTY") return "mult"
    if (mark.code === "NOTCFM") return "unconfirmed"
  }
  return null
}

export function describeStatus(status: SpotStatus): string {
  switch (status) {
    case "unconfirmed":
      return "Worked, not confirmed (from your logger)"
    case "dupe":
      return "Duplicate: already worked"
    case "mult":
      return "New multiplier"
    case "new":
      return "Needed, not a new multiplier"
    default:
      return ""
  }
}

// --- Reading a log --------------------------------------------------------

/** ADIF band names and frequency in MHz to the band names Fathom uses (meters, no "m"). */
function adifBand(band: string | undefined, freqMhz: string | undefined): string {
  if (band) {
    const meters = /^(\d+)\s*m$/i.exec(band.trim())
    if (meters) return meters[1]
  }
  const mhz = Number(freqMhz)
  return Number.isFinite(mhz) && mhz > 0 ? bandOfKhz(mhz * 1000) : ""
}

/** Contacts in an ADIF file. Records without a call or a known band are skipped, and so are heard-only (SWL) records. */
export function readAdif(text: string): Contact[] {
  const body = text.includes("<EOH>") || text.includes("<eoh>") ? text.split(/<eoh>/i).slice(1).join("") : text
  const out: Contact[] = []
  for (const record of body.split(/<eor>/i)) {
    const fields: Record<string, string> = {}
    const pattern = /<([a-z_0-9]+):(\d+)(?::[a-z])?>/gi
    let match: RegExpExecArray | null
    while ((match = pattern.exec(record))) {
      const length = Number(match[2])
      fields[match[1].toLowerCase()] = record.slice(match.index + match[0].length, match.index + match[0].length + length)
    }
    if ((fields.swl ?? "").trim().toUpperCase() === "Y") continue
    const call = (fields.call ?? "").trim().toUpperCase()
    const band = adifBand(fields.band, fields.freq)
    if (call && band) out.push({ call, band })
  }
  return out
}

/** Contacts in a Cabrillo log: `QSO: freq mode date time mycall ... theircall ...`. */
export function readCabrillo(text: string): Contact[] {
  const out: Contact[] = []
  for (const line of text.split(/\r?\n/)) {
    if (!/^QSO:/i.test(line)) continue
    const words = line.trim().split(/\s+/)
    const khz = Number(words[1])
    const band = bandOfKhz(khz)
    if (!band) continue
    // Your call is word 5; theirs is the first call after your sent exchange.
    const call = words
      .slice(6)
      .map((word) => word.toUpperCase())
      .find((word) => looksLikeCall(word))
    if (call) out.push({ call, band })
  }
  return out
}

/** Read whichever format the file is. */
export function readLog(text: string): Contact[] {
  if (/^QSO:/im.test(text) && /START-OF-LOG/i.test(text)) return readCabrillo(text)
  return readAdif(text)
}

/** One entry per call and band. */
export function mergeLog(log: Contact[], more: Contact[]): Contact[] {
  const seen = new Set(log.map((qso) => `${qso.call}|${qso.band}`))
  const out = log.slice()
  for (const qso of more) {
    const key = `${qso.call}|${qso.band}`
    if (seen.has(key)) continue
    seen.add(key)
    out.push(qso)
  }
  return out
}

export function removeContact(log: Contact[], call: string, band: string): Contact[] {
  const upper = call.toUpperCase()
  return log.filter((qso) => !(qso.call === upper && qso.band === band))
}

export function readSavedLog(raw: string | null): Contact[] {
  try {
    const parsed = JSON.parse(raw ?? "[]") as unknown
    if (!Array.isArray(parsed)) return []
    return parsed.flatMap((item) => {
      const { call, band } = (item ?? {}) as { call?: unknown; band?: unknown }
      return typeof call === "string" && typeof band === "string" && call && band ? [{ call: call.toUpperCase(), band }] : []
    })
  } catch {
    return []
  }
}

// --- Cut numbers ---------------------------------------------------------

const CUT: Record<string, string> = { T: "0", O: "0", A: "1", U: "2", V: "3", E: "5", B: "7", D: "8", N: "9" }

/**
 * A report or serial with contest cut numbers spelled out: 5NN → 599,
 * 1TT → 100, ENN → 599. Words that are not numbers come back as they are.
 */
export function uncut(word: string): string {
  const upper = word.toUpperCase()
  if (!/^[0-9TOAUVEBDN]+$/.test(upper)) return word
  const hasDigit = /\d/.test(upper)
  const report = /^[5E][N9][N9]$/.test(upper)
  const zeros = /^T{2,}$/.test(upper)
  if (!hasDigit && !report && !zeros) return word
  return [...upper].map((ch) => CUT[ch] ?? ch).join("")
}

/** Apply what the logger reported: adds and deletes, in order. */
export function applyLogEvents(log: Contact[], events: { kind: "add" | "delete"; call: string; band: string }[]): Contact[] {
  let out = log
  for (const event of events) {
    out = event.kind === "add" ? mergeLog(out, [{ call: event.call.toUpperCase(), band: event.band }]) : removeContact(out, event.call, event.band)
  }
  return out
}
