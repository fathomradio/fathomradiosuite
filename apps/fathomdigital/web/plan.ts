// The frequencies each mode is usually found at. The operator can change them.
// These are places other stations use by habit. They are no license to send.

import { HELL } from "./strips.ts"
import type { RadioView } from "./api.ts"
import { bandOf, BANDS, type BandName } from "@fathom/map/pins"

/** What an entry is for. Speeds of one mode share its places. */
export const PLAN_MODES = { ft8: "FT8", ft4: "FT4", js8: "JS8", wspr: "WSPR", psk: "PSK", rtty: "RTTY", tones: "DominoEX, THOR, MFSK, Olivia, Contestia and MT63", hell: "Hell", packet: "Packet 1200", hf: "Packet 300", navtex: "NAVTEX" } as const
export type PlanMode = keyof typeof PLAN_MODES

export type Region = "" | "1" | "2" | "3"
export const REGIONS: Record<Region, string> = { "": "Anywhere", "1": "Region 1, Europe and Africa", "2": "Region 2, Americas", "3": "Region 3, Asia and Pacific" }

export type Place = {
  id: string
  mode: PlanMode
  /** The radio's dial, in hertz. */
  hz: number
  /** What to set the radio to, such as `USB`. Empty leaves it alone. */
  rig: string
  region: Region
  note: string
  /** The one to use first on its band. */
  main: boolean
  /** Added or changed here. */
  own?: boolean
}

const usual = (mode: PlanMode, rig: string, mhz: number[], region: Region = "", note = "", main = true): Place[] =>
  mhz.map((m) => {
    const hz = Math.round(m * 1e6)
    return { id: `${mode}-${hz}${region && `-${region}`}`, mode, hz, rig, region, note, main }
  })

export const USUAL: Place[] = [
  ...usual("ft8", "USB", [1.84, 3.573, 7.074, 10.136, 14.074, 18.1, 21.074, 24.915, 28.074, 50.313, 144.174]),
  ...usual("ft4", "USB", [3.575, 7.0475, 10.14, 14.08, 18.104, 21.14, 24.919, 28.18, 50.318, 144.17]),
  ...usual("js8", "USB", [1.842, 3.578, 7.078, 10.13, 14.078, 18.104, 21.078, 24.922, 28.078, 50.318]),
  // Signals are 1400 to 1600 Hz above the dial.
  ...usual("wspr", "USB", [1.8366, 3.5686, 7.0386, 10.1387, 14.0956, 18.1046, 21.0946, 24.9246, 28.1246, 50.293, 144.489]),
  ...usual("psk", "USB", [1.838, 3.58, 7.07, 10.142, 14.07, 18.1, 21.07, 24.92, 28.12]),
  ...usual("psk", "USB", [7.04], "1", "", false),
  ...usual("rtty", "", [3.58, 7.04, 10.14, 14.08, 18.1, 21.08, 24.92, 28.08]),
  ...usual("packet", "FM", [144.39], "2", "APRS"),
  ...usual("packet", "FM", [144.8], "1", "APRS"),
  ...usual("hf", "USB", [10.1476], "", "APRS"),
  // The receiver looks for these 1700 Hz above the dial.
  ...usual("navtex", "USB", [0.4883, 0.5163, 4.2078], "", "1700 Hz below the channel"),
]

/** Every band has one entry that comes first, for each mode and region. */
const slot = (p: Place) => `${p.mode} ${bandOf(p.hz) ?? p.hz} ${p.region}`

/** Which plan entries a mode of the receiver uses. */
export function planMode(mode: string): PlanMode | undefined {
  if (mode === "ft8" || mode === "ft4" || mode === "wspr" || mode === "navtex") return mode
  if (mode.startsWith("js8")) return "js8"
  if (mode in HELL) return "hell"
  if (/tones|domino|thor|mfsk|olivia|contestia|mt63/.test(mode)) return "tones"
  if (mode.includes("psk")) return "psk"
  if (mode.includes("rtty")) return "rtty"
  return mode === "packet-1200" ? "packet" : mode === "packet-300" ? "hf" : undefined
}

export type Plan = Place[]

/** Add or change an entry. A main one takes the place of the main one before it. */
export function put(plan: Plan, place: Place): Plan {
  const next = { ...place, own: true }
  const rest = plan.filter((p) => p.id !== place.id).map((p) => (next.main && p.main && slot(p) === slot(next) ? { ...p, main: false, own: true } : p))
  return [...rest, next].sort((a, b) => a.hz - b.hz)
}

export const drop = (plan: Plan, id: string): Plan => plan.filter((p) => p.id !== id)

/** Why an entry cannot be kept, or null. */
export function whyNot(p: Pick<Place, "hz" | "rig">): string | null {
  if (!Number.isInteger(p.hz) || p.hz < 10_000 || p.hz > 300e9) return "Enter a frequency from 0.01 to 300000 MHz"
  if (p.rig && !/^[A-Z0-9-]{1,16}$/.test(p.rig)) return "The radio's mode has letters, digits and dashes only"
  return null
}

const KEY = "fathom.digital.plan"
const MAX = 500

export function readPlan(store: Pick<Storage, "getItem"> = localStorage): Plan {
  let list: unknown
  try {
    list = JSON.parse(store.getItem(KEY) ?? "null")
  } catch {
    return USUAL
  }
  if (!Array.isArray(list)) return USUAL
  const text = (v: unknown, most: number) => (typeof v === "string" ? v.slice(0, most) : "")
  const ids = new Set<string>()
  let plan: Plan = []
  for (const v of list.slice(0, MAX) as Partial<Place>[]) {
    if (typeof v !== "object" || v === null || !(String(v.mode) in PLAN_MODES) || typeof v.id !== "string" || ids.has(v.id)) continue
    const p: Place = { id: v.id, mode: v.mode!, hz: Number(v.hz), rig: text(v.rig, 16), region: v.region !== undefined && v.region in REGIONS ? v.region : "", note: text(v.note, 80), main: v.main === true, ...(v.own === true && { own: true }) }
    if (whyNot(p)) continue
    ids.add(p.id)
    plan.push(p)
  }
  // Two main ones in one slot: the first stays.
  const first = new Set<string>()
  plan = plan.map((p) => {
    const main = p.main && !first.has(slot(p))
    if (main) first.add(slot(p))
    return { ...p, main }
  })
  return plan
}

export const savePlan = (plan: Plan, store: Pick<Storage, "setItem"> = localStorage) => store.setItem(KEY, JSON.stringify(plan))

/** The entries that count for this mode and region. */
export const placesFor = (plan: Plan, mode: PlanMode, region: Region): Place[] =>
  plan.filter((p) => p.mode === mode && (!p.region || !region || p.region === region))

/** The bands of a mode, each with the entry to use first. */
export function bandsOf(places: Place[]): { band: string; place: Place }[] {
  const bands = new Map<string, Place>()
  for (const p of places) {
    const band = bandOf(p.hz) ?? `${(p.hz / 1000).toFixed(0)} kHz`
    const old = bands.get(band)
    if (!old || (p.main && !old.main)) bands.set(band, p)
  }
  return [...bands].map(([band, place]) => ({ band, place }))
}

/**
 * Where a mode should be when the dial is at `hz`: nowhere else when an entry
 * is there already, else the first one of the band, else the closest.
 */
export function placeAt(places: Place[], hz: number): { here: Place | null; go: Place | null } {
  const here = places.find((p) => Math.abs(p.hz - hz) <= 5) ?? null
  if (here || !hz || !places.length) return { here, go: null }
  const band = bandOf(hz)
  const near = (list: Place[]) => list.toSorted((a, b) => Math.abs(a.hz - hz) - Math.abs(b.hz - hz))[0] ?? null
  const inBand = places.filter((p) => band && bandOf(p.hz) === band)
  return { here: null, go: inBand.find((p) => p.main) ?? near(inBand) ?? near(places) }
}

/** What reads the entries of each kind. */
const READS: Record<PlanMode, string> = { ft8: "ft8", ft4: "ft4", js8: "js8-normal", wspr: "wspr", psk: "find_psk", rtty: "find_rtty", tones: "find_tones", hell: "hell", packet: "packet-1200", hf: "packet-300", navtex: "navtex" }

/**
 * The mode to read when the radio's dial has come to `hz`. Null away from the
 * plan, when `mode` belongs there already, and where several kinds share a place.
 */
export function modeFor(plan: Plan, region: Region, hz: number, mode: string): string | null {
  const kinds = new Set(plan.filter((p) => Math.abs(p.hz - hz) <= 5 && (!p.region || !region || p.region === region)).map((p) => p.mode))
  const now = planMode(mode)
  if (kinds.size !== 1 || (now && kinds.has(now))) return null
  return READS[[...kinds][0]!]
}

/**
 * What to tell the radio about its mode. Nothing when it already is on that
 * sideband or in FM, since `PKTUSB` or `USB-D` is `USB` with the data input.
 */
export const rigMode = (want: string, now: string): string | null => (!want || now.toUpperCase().includes(want.toUpperCase()) ? null : want)

/**
 * The radio as the mode in use hears it: on its first dial, or on the second.
 * A second dial that is not there is never replaced by the first.
 */
export function heardOn(radio: RadioView | null, second: boolean): RadioView | null {
  if (!second || !radio?.connected) return radio
  const other = radio.second
  if (!other) return { ...radio, connected: false, hz: 0, mode: "", why: "The station does not read a second dial of the radio" }
  return { ...radio, hz: other.problem ? 0 : other.hz, mode: other.mode, stale: radio.stale || other.problem !== null, why: radio.why ?? other.problem }
}

/** `14.074.000`, as radios show it. */
export function dialText(hz: number): string {
  const text = String(Math.round(hz)).padStart(7, "0")
  return `${text.slice(0, -6)}.${text.slice(-6, -3)}.${text.slice(-3)}`
}

export { bandOf, BANDS, type BandName }
