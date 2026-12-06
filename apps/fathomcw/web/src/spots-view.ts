import type { Spot } from "./types"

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
  descending: false,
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

/** Basic ADIF 3. One record per spot. Frequency is megahertz. */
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
        "<EOR>",
      ].join("\n")
    })
    .join("\n")
  return `${header}${body}${body ? "\n" : ""}`
}

export type SpotLimits = { cqOnly: boolean; minSnrDb: number; wpmMin: number; wpmMax: number }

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
