// Fixed points on the CW bands, drawn as faint lines on the waterfall so the
// operator can see where the CW segment ends, where the QRP and FT8 watering
// holes are, and where the NCDXF beacons sit. US license edges are optional.
//
// Where the CW segment ends depends on the operator's IARU region (Region 1:
// Europe, Africa, Middle East; Region 2: the Americas; Region 3: Asia and the
// Pacific), taken from the regions' own HF band plans (R1 2016, R2 2016, R3
// 2019). "Contest" runs CW up to each band's FT8 frequency, where big CW
// contests spill over. They are a guide, not a rule: check your own
// country's plan.

import { BANDS, bandOf } from "./bands.ts"

export type PlanKind = "edge" | "cw-end" | "qrp" | "ft8" | "beacon" | "license"

export type PlanMark = { khz: number; label: string; kind: PlanKind; title: string }

export type PlanRegion = "r1" | "r2" | "r3" | "contest"

export const PLAN_REGIONS: { id: PlanRegion; label: string }[] = [
  { id: "r1", label: "IARU Region 1 (Europe, Africa, Middle East)" },
  { id: "r2", label: "IARU Region 2 (Americas)" },
  { id: "r3", label: "IARU Region 3 (Asia, Pacific)" },
  { id: "contest", label: "CW contest (CW up to the FT8 frequency)" },
]

export const DEFAULT_REGION: PlanRegion = "r2"

/** Top of the CW segment on each band, by region. Bands not listed (60 m, 2 m) have none. */
const CW_TOP: Record<PlanRegion, Record<string, number>> = {
  r1: { "160": 1_838, "80": 3_570, "40": 7_040, "30": 10_130, "20": 14_070, "17": 18_095, "15": 21_070, "12": 24_915, "10": 28_070, "6": 50_100 },
  r2: { "160": 1_839, "80": 3_570, "40": 7_040, "30": 10_130, "20": 14_070, "17": 18_095, "15": 21_070, "12": 24_915, "10": 28_070, "6": 50_100 },
  r3: { "160": 1_830, "80": 3_535, "40": 7_030, "30": 10_130, "20": 14_070, "17": 18_095, "15": 21_070, "12": 24_915, "10": 28_070, "6": 50_100 },
  // No contests on 30, 17 and 12 m: those keep the IARU ends.
  contest: { "160": 1_840, "80": 3_573, "40": 7_074, "30": 10_130, "20": 14_074, "17": 18_095, "15": 21_074, "12": 24_915, "10": 28_074, "6": 50_100 },
}

/** The CW segment of the band holding `khz`: the band's low edge up to the region's CW end. */
export function cwSegment(khz: number, region: PlanRegion): { lowKhz: number; highKhz: number } | null {
  const name = bandOf(khz)
  const top = name ? CW_TOP[region][name] : undefined
  const band = BANDS.find((candidate) => candidate.name === name)
  return band && top ? { lowKhz: band.lowKhz, highKhz: top } : null
}

/**
 * Whether a station at `khz` is in a CW segment. Outside the listed bands, or
 * on a band with no CW segment (60 m, 2 m), everything counts: hiding a whole
 * band because of a transverter offset would be worse than showing too much.
 */
export function inCwSegment(khz: number, region: PlanRegion): boolean {
  if (!Number.isFinite(khz)) return true
  const name = bandOf(khz)
  if (!name || !CW_TOP[region][name]) return true
  const segment = cwSegment(khz, region)
  return segment !== null && khz >= segment.lowKhz && khz <= segment.highKhz
}

const QRP = [1_810, 3_560, 7_030, 10_106, 14_060, 18_086, 21_060, 24_906, 28_060]

export type CallingPreset = { band: string; khz: number; note: string }

/**
 * Where low-power CW stations call. 60, 6 and 2 m have no agreed low-power
 * frequency, so those open where CW is used and say so. A guide, like the rest.
 */
export const CALLING: CallingPreset[] = BANDS.flatMap((band) => {
  const khz = QRP.find((at) => at >= band.lowKhz && at <= band.highKhz)
  if (khz) return [{ band: band.name, khz, note: "Low-power CW calling frequency" }]
  const cw = { "60": 5_352, "6": 50_090, "2": 144_050 }[band.name]
  return cw ? [{ band: band.name, khz: cw, note: "CW activity. No low-power frequency is agreed here" }] : []
})

const FT8 = [1_840, 3_573, 7_074, 10_136, 14_074, 18_100, 21_074, 24_915, 28_074, 50_313]

/** The NCDXF/IARU beacons share these. Each sends in CW, in turn. */
export const NCDXF = [14_100, 18_110, 21_150, 24_930, 28_200]

/** Where US General (and Advanced) CW privileges start; below is Extra only. */
const US_GENERAL = [3_525, 7_025, 14_025, 21_025]

const REGION_NAME: Record<PlanRegion, string> = { r1: "IARU Region 1", r2: "IARU Region 2", r3: "IARU Region 3", contest: "contest" }

/** The band plan marks for one region. */
export function bandPlanFor(region: PlanRegion): PlanMark[] {
  return [
    ...BANDS.flatMap((band) => [
      { khz: band.lowKhz, label: "edge", kind: "edge" as const, title: `${band.name} m band edge` },
      { khz: band.highKhz, label: "edge", kind: "edge" as const, title: `${band.name} m band edge` },
    ]),
    // Where the CW end is the FT8 frequency (contest), the FT8 line says it.
    ...Object.entries(CW_TOP[region])
      .filter(([, khz]) => !FT8.includes(khz))
      .map(([band, khz]) => ({
      khz,
      label: "CW end",
      kind: "cw-end" as const,
      title: `${band} m: CW segment ends (${REGION_NAME[region]})`,
    })),
    ...QRP.map((khz) => ({ khz, label: "QRP", kind: "qrp" as const, title: "QRP CW calling frequency" })),
    ...FT8.map((khz) => ({ khz, label: "FT8", kind: "ft8" as const, title: "FT8 dial frequency: digital signals start here" })),
    ...NCDXF.map((khz) => ({ khz, label: "NCDXF", kind: "beacon" as const, title: "NCDXF/IARU beacon frequency" })),
  ]
}

export const BAND_PLAN: PlanMark[] = bandPlanFor(DEFAULT_REGION)

export const US_LICENSE_MARKS: PlanMark[] = US_GENERAL.map((khz) => ({
  khz,
  label: "Extra | General",
  kind: "license" as const,
  title: "US: Extra-only CW below, General and Advanced from here up",
}))

/** Marks inside `lowKhz`..`highKhz`, in frequency order. */
export function planMarksIn(lowKhz: number, highKhz: number, usEdges: boolean, region: PlanRegion = DEFAULT_REGION): PlanMark[] {
  if (!(highKhz > lowKhz)) return []
  const plan = bandPlanFor(region)
  const all = usEdges ? [...plan, ...US_LICENSE_MARKS] : plan
  return all.filter((mark) => mark.khz >= lowKhz && mark.khz <= highKhz).sort((a, b) => a.khz - b.khz)
}

// --- Bookmarks -------------------------------------------------------------

export type Bookmark = { khz: number; label: string }

/** Two bookmarks this close are the same spot on the dial. */
const SAME_BOOKMARK_KHZ = 0.05

/** Add a bookmark, or rename the one already at that frequency. Kept in frequency order. */
export function addBookmark(list: Bookmark[], khz: number, label: string): Bookmark[] {
  if (!Number.isFinite(khz) || khz <= 0) return list
  const rounded = Math.round(khz * 100) / 100
  const name = label.trim().slice(0, 40) || `${rounded.toFixed(1)} kHz`
  const rest = list.filter((mark) => Math.abs(mark.khz - rounded) >= SAME_BOOKMARK_KHZ)
  return [...rest, { khz: rounded, label: name }].sort((a, b) => a.khz - b.khz)
}

/** A bookmark's name as shown. A label that is only a frequency shows to 0.1 kHz, as the bookmark list does. */
export function bookmarkName(mark: Bookmark): string {
  return /^\d+(\.\d+)? kHz$/.test(mark.label) ? `${mark.khz.toFixed(1)} kHz` : mark.label
}

export function removeBookmark(list: Bookmark[], khz: number): Bookmark[] {
  return list.filter((mark) => Math.abs(mark.khz - khz) >= SAME_BOOKMARK_KHZ)
}

export function renameBookmark(list: Bookmark[], khz: number, label: string): Bookmark[] {
  return list.map((mark) => (Math.abs(mark.khz - khz) < SAME_BOOKMARK_KHZ ? { ...mark, label: label.slice(0, 40) } : mark))
}

/** Saved bookmarks, with anything malformed dropped. At most 200. */
export function readBookmarks(value: unknown): Bookmark[] {
  if (!Array.isArray(value)) return []
  const out: Bookmark[] = []
  for (const item of value) {
    if (!item || typeof item !== "object") continue
    const { khz, label } = item as { khz?: unknown; label?: unknown }
    if (typeof khz !== "number" || !Number.isFinite(khz) || khz <= 0) continue
    out.push({ khz, label: typeof label === "string" ? label.slice(0, 40) : "" })
    if (out.length >= 200) break
  }
  return out.sort((a, b) => a.khz - b.khz)
}

/**
 * Where a frequency sits across the visible waterfall, 0 to 1, or null when
 * it is off screen. `rfAt(offset)` is the receiver's mapping from audio (or
 * I/Q) offset to RF in hertz; it is a straight line, so two points invert it.
 */
export function offsetForRf(rfHzValue: number, rfAt: (offsetHz: number) => number): number | null {
  const base = rfAt(0)
  const slope = rfAt(1000) - base
  if (!Number.isFinite(base) || !Number.isFinite(slope) || Math.abs(slope) < 1e-6) return null
  return ((rfHzValue - base) / slope) * 1000
}
