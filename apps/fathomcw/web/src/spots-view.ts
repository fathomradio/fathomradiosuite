import type { Spot } from "./types"
import { CALL_SHAPE, baseCall } from "./stations.ts"

export type TrackedSpot = Spot & { seenAt: number }

export type SpotSort = "utc" | "call" | "khz" | "wpm" | "db"
export type SpotValidity = "all" | "confirmed" | "unconfirmed"

export type SpotQuery = {
  band: string
  call: string
  validity: SpotValidity
  sort: SpotSort
  descending: boolean
}

export const DEFAULT_SPOT_QUERY: SpotQuery = {
  band: "",
  call: "",
  validity: "all",
  sort: "utc",
  // Newest first: a new spot lands at the top of the list.
  descending: true,
}

export function bandOfKhz(khz: number) {
  if (khz >= 1_800 && khz <= 2_000) return "160"
  if (khz >= 3_500 && khz <= 4_000) return "80"
  if (khz >= 5_330 && khz <= 5_407) return "60"
  if (khz >= 7_000 && khz <= 7_300) return "40"
  if (khz >= 10_100 && khz <= 10_150) return "30"
  if (khz >= 14_000 && khz <= 14_350) return "20"
  if (khz >= 18_068 && khz <= 18_168) return "17"
  if (khz >= 21_000 && khz <= 21_450) return "15"
  if (khz >= 24_890 && khz <= 24_990) return "12"
  if (khz >= 28_000 && khz <= 29_700) return "10"
  if (khz >= 50_000 && khz <= 54_000) return "6"
  if (khz >= 144_000 && khz <= 148_000) return "2"
  return ""
}

export function spotKey(spot: { callsign: string; frequencyKhz: number }) {
  return `${spot.callsign}|${spot.frequencyKhz.toFixed(1)}`
}

export function hideSpots(rows: TrackedSpot[], hidden: Set<string>) {
  for (const row of rows) hidden.add(spotKey(row))
}

/** Drop expired rows, skip calls the operator cleared, and refresh the rest. */
export function applySpotFeed(
  previous: TrackedSpot[],
  incoming: Spot[],
  now: number,
  ttlMs: number,
  hidden: Set<string>,
) {
  const present = new Set(incoming.map(spotKey))
  for (const key of hidden) {
    if (!present.has(key)) hidden.delete(key)
  }
  return mergeSpots(
    previous.filter((spot) => !hidden.has(spotKey(spot))),
    incoming.filter((spot) => !hidden.has(spotKey(spot))),
    now,
    ttlMs,
  )
}

export function mergeSpots(previous: TrackedSpot[], incoming: Spot[], now: number, ttlMs: number): TrackedSpot[] {
  const kept = previous.filter((spot) => now - spot.seenAt <= ttlMs)
  for (const spot of incoming) {
    const index = kept.findIndex(
      (row) => row.callsign === spot.callsign && Math.abs(row.frequencyKhz - spot.frequencyKhz) < 0.15,
    )
    const tracked = { ...spot, seenAt: now }
    if (index >= 0) kept[index] = tracked
    else kept.push(tracked)
  }
  return kept
}

export function filterSpots(rows: TrackedSpot[], query: SpotQuery): TrackedSpot[] {
  const call = query.call.trim().toUpperCase()
  return rows.filter((spot) => {
    if (query.band && bandOfKhz(spot.frequencyKhz) !== query.band) return false
    if (call && !spot.callsign.toUpperCase().includes(call)) return false
    if (query.validity === "confirmed" && !spot.confirmed) return false
    if (query.validity === "unconfirmed" && spot.confirmed) return false
    return true
  })
}

export function sortSpots(rows: TrackedSpot[], query: SpotQuery): TrackedSpot[] {
  const copy = rows.slice()
  const sign = query.descending ? -1 : 1
  copy.sort((a, b) => {
    switch (query.sort) {
      case "call":
        return sign * a.callsign.localeCompare(b.callsign)
      case "khz":
        return sign * (a.frequencyKhz - b.frequencyKhz)
      case "wpm":
        return sign * (a.wpm - b.wpm)
      case "db":
        return sign * (a.snrDb - b.snrDb)
      default:
        return sign * (a.seenAt - b.seenAt || a.timeUtc.localeCompare(b.timeUtc))
    }
  })
  return copy
}

function csvCell(value: string) {
  if (/[",\n]/.test(value)) return `"${value.replaceAll('"', '""')}"`
  return value
}

export function spotsToCsv(rows: TrackedSpot[]) {
  const lines = ["call,khz,wpm,db,utc,confirmed,text"]
  for (const spot of rows) {
    lines.push(
      [
        csvCell(spot.callsign),
        spot.frequencyKhz.toFixed(1),
        spot.wpm.toFixed(0),
        spot.snrDb.toFixed(0),
        csvCell(spot.timeUtc),
        spot.confirmed ? "yes" : "no",
        csvCell(spot.text),
      ].join(","),
    )
  }
  return `${lines.join("\n")}\n`
}

function adif(name: string, value: string) {
  return `<${name}:${value.length}>${value}`
}

/**
 * Basic ADIF 3. One record per spot, marked SWL: the station was heard, not
 * worked, so a logger keeps it apart from contacts. Frequency is megahertz.
 */
export function spotsToAdif(rows: TrackedSpot[], yyyymmdd: string) {
  const header = "Fathom ADIF export\n<ADIF_VER:5>3.1.4\n<PROGRAMID:6>Fathom\n<EOH>\n"
  const body = rows
    .map((spot) => {
      const mhz = (spot.frequencyKhz / 1000).toFixed(5)
      const time = spot.timeUtc.replace(/\D/g, "").padStart(4, "0").slice(-4)
      return [
        adif("CALL", spot.callsign),
        adif("FREQ", mhz),
        adif("MODE", "CW"),
        adif("QSO_DATE", yyyymmdd),
        adif("TIME_ON", time),
        adif("SWL", "Y"),
        adif("COMMENT", `Heard ${spot.snrDb.toFixed(0)} dB ${spot.wpm.toFixed(0)} WPM`),
        "<EOR>",
      ].join("\n")
    })
    .join("\n")
  return `${header}${body}${body ? "\n" : ""}`
}

export type SpotLimits = { cqOnly: boolean; minSnrDb: number; wpmMin: number; wpmMax: number }

export type SpotActivity = {
  /** CQ (or TEST), DX, BEACON, NCDXF, QSO (answering someone), or "". */
  tag: "CQ" | "DX" | "BEACON" | "NCDXF" | "QSO" | ""
  /** For QSO: the call being answered. */
  to?: string
}

const NCDXF = new Set([
  "4U1UN", "VE8AT", "W6WX", "KH6RS", "ZL6B", "VK6RBP", "JA2IGY", "RR9O", "VR2B", "4S7B", "ZS6DN",
  "5Z4B", "4X6TU", "OH2B", "CS3B", "LU4AA", "OA4B", "YV5B",
])
const CALLISH = new RegExp(`^(?:[A-Z0-9]{1,4}/)?(?:${CALL_SHAPE.source.slice(1, -1)})(?:/[A-Z0-9]{1,4})?$`)

/**
 * What the station is doing, from its copy. Matches the tags the telnet port
 * sends (CQ, DX, BEACON, NCDXF), plus QSO for an answer such as
 * "K1AMXT DE N7AMQX": N7AMQX is working K1AMXT. The newest exchange wins, so a
 * station that called CQ and is now answering shows QSO.
 */
export function spotActivity(spot: { text: string; callsign: string }): SpotActivity {
  const home = baseCall(spot.callsign)
  if (NCDXF.has(home)) return { tag: "NCDXF" }
  const words = spot.text.toUpperCase().split(/[^A-Z0-9/]+/).filter(Boolean)
  if (words.includes("BEACON") || words.includes("VVV")) return { tag: "BEACON" }
  let lastCq = -1
  let lastAnswer = -1
  let to = ""
  for (let n = 0; n < words.length; n += 1) {
    if (words[n] === "CQ" || words[n] === "TEST") lastCq = n
    if (words[n] === "DE" && n > 0 && n + 1 < words.length && baseCall(words[n + 1]) === home) {
      const them = words[n - 1]
      if (CALLISH.test(them) && baseCall(them) !== home) {
        lastAnswer = n
        to = them
      }
    }
  }
  if (lastAnswer > lastCq) return { tag: "QSO", to }
  if (lastCq >= 0) return { tag: "CQ" }
  if (words.includes("DX")) return { tag: "DX" }
  return { tag: "" }
}

/** The spot text shows the station calling CQ or TEST, so it is a running station. */
export function isCalling(spot: { text: string }) {
  return /\b(CQ|TEST)\b/.test(spot.text)
}

/** The operator's standing filters: CQ only, weakest SNR, and a speed range (wpmMax 0 = none). */
export function limitSpots<T extends Spot>(rows: T[], limits: SpotLimits): T[] {
  return rows.filter((spot) => {
    if (limits.cqOnly && !isCalling(spot)) return false
    if (spot.snrDb < limits.minSnrDb) return false
    if (spot.wpm < limits.wpmMin) return false
    if (limits.wpmMax > 0 && spot.wpm > limits.wpmMax) return false
    return true
  })
}
