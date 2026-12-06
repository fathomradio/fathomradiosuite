// Fixed points on the CW bands, drawn as faint lines on the waterfall so the
// operator can see where the CW segment ends, where the QRP and FT8 watering
// holes are, and where the NCDXF beacons sit. US license edges are optional.
//
// The CW ends follow the IARU Region 1 and 2 plans, which agree on these
// bands. They are a guide, not a rule: check your own country's plan.

import { BANDS } from "./bands.ts"

export type PlanKind = "edge" | "cw-end" | "qrp" | "ft8" | "beacon" | "license"

export type PlanMark = { khz: number; label: string; kind: PlanKind; title: string }

const CW_END: [number, string][] = [
  [1_838, "160"],
  [3_570, "80"],
  [7_040, "40"],
  [10_130, "30"],
  [14_070, "20"],
  [18_095, "17"],
  [21_070, "15"],
  [24_915, "12"],
  [28_070, "10"],
]

const QRP = [3_560, 7_030, 10_106, 14_060, 18_086, 21_060, 24_906, 28_060]

const FT8 = [1_840, 3_573, 7_074, 10_136, 14_074, 18_100, 21_074, 24_915, 28_074, 50_313]

const NCDXF = [14_100, 18_110, 21_150, 24_930, 28_200]

/** Where US General (and Advanced) CW privileges start; below is Extra only. */
const US_GENERAL = [3_525, 7_025, 14_025, 21_025]

export const BAND_PLAN: PlanMark[] = [
  ...BANDS.flatMap((band) => [
    { khz: band.lowKhz, label: "edge", kind: "edge" as const, title: `${band.name} m band edge` },
    { khz: band.highKhz, label: "edge", kind: "edge" as const, title: `${band.name} m band edge` },
  ]),
  ...CW_END.map(([khz, band]) => ({ khz, label: "CW end", kind: "cw-end" as const, title: `${band} m: narrow-band CW segment ends (IARU)` })),
  ...QRP.map((khz) => ({ khz, label: "QRP", kind: "qrp" as const, title: "QRP CW calling frequency" })),
  ...FT8.map((khz) => ({ khz, label: "FT8", kind: "ft8" as const, title: "FT8 dial frequency: digital signals start here" })),
  ...NCDXF.map((khz) => ({ khz, label: "NCDXF", kind: "beacon" as const, title: "NCDXF/IARU beacon frequency" })),
]

export const US_LICENSE_MARKS: PlanMark[] = US_GENERAL.map((khz) => ({
  khz,
  label: "Extra | General",
  kind: "license" as const,
  title: "US: Extra-only CW below, General and Advanced from here up",
}))

/** Marks inside `lowKhz`..`highKhz`, in frequency order. */
export function planMarksIn(lowKhz: number, highKhz: number, usEdges: boolean): PlanMark[] {
  if (!(highKhz > lowKhz)) return []
  const all = usEdges ? [...BAND_PLAN, ...US_LICENSE_MARKS] : BAND_PLAN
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
  const name = label.trim().slice(0, 40) || `${rounded.toFixed(2)} kHz`
  const rest = list.filter((mark) => Math.abs(mark.khz - rounded) >= SAME_BOOKMARK_KHZ)
  return [...rest, { khz: rounded, label: name }].sort((a, b) => a.khz - b.khz)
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
