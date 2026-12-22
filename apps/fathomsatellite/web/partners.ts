// Stations the operator plans to work through a satellite. No DOM here.
import { parseLocator } from "@fathom/map/geo"
import type { Pass } from "./passes.ts"

export interface Partner {
  call: string
  grid: string
  heightM: number
  /** The lowest elevation the partner can use. */
  minElevation: number
  notes: string
  active: boolean
}

/** The time both stations have the satellite in one pass. */
export interface Shared { call: string; start: number; end: number; partnerPeak: number }

/** What the passes hold for the partners, by `passKey`. */
export interface Plan {
  shared: ReadonlyMap<string, readonly Shared[]>
  /** Partners too far away for a satellite, as `satellite:call`. */
  never: ReadonlySet<string>
}
export const NO_PLAN: Plan = { shared: new Map(), never: new Set() }

export const MAX_PARTNERS = 50
const FEET = 0.3048

const isCall = (text: string) => /^(?=.*[A-Z])(?=.*\d)[A-Z0-9/]{3,15}$/.test(text)

/** One stored partner, or null when it cannot be used. */
export function checkPartner(v: unknown): Partner | null {
  const p = (v && typeof v === "object" ? v : {}) as Partial<Record<keyof Partner, unknown>>
  const call = String(p.call ?? "").trim().toUpperCase()
  const cell = parseLocator(String(p.grid ?? "").trim())
  const heightM = Number(p.heightM ?? 0)
  const minElevation = Number(p.minElevation ?? 0)
  if (!isCall(call) || !cell || cell.pairs < 2 || !(heightM >= -500 && heightM <= 10000) || !(minElevation >= 0 && minElevation <= 60)) return null
  return { call, grid: cell.locator, heightM, minElevation, notes: String(p.notes ?? "").slice(0, 200), active: p.active !== false }
}

// A height or an elevation needs its unit, so a number in a note stays there.
const LINE = /^(\S+?)[\s,;]+([A-R]{2}\d{2}\w*)(?:[\s,;]+(-?\d+(?:\.\d+)?)\s*(m|ft|feet)(?![a-z]))?(?:[\s,;]+(\d+(?:\.\d+)?)\s*(?:°|deg)(?![a-z]))?(?:[\s,;]+(.*))?$/i

/** `N0CALL FN31pr 120 ft 5° notes`, with only the call and grid needed. */
export function parsePartner(line: string): Partner | null {
  const m = LINE.exec(line.trim())
  if (!m) return null
  const height = Number(m[3] ?? 0) * (m[4] && m[4].toLowerCase() !== "m" ? FEET : 1)
  return checkPartner({ call: m[1], grid: m[2], heightM: Math.round(height), minElevation: Number(m[5] ?? 0), notes: m[6]?.trim() ?? "", active: true })
}

export const partnerLine = (p: Omit<Partner, "active">) =>
  `${p.call} ${p.grid} ${p.heightM} m ${p.minElevation}°${p.notes ? ` ${p.notes}` : ""}`

/** `partners` with the lines of `text` added, or put in place of the same call. */
export function pastePartners(partners: readonly Partner[], text: string): { partners: Partner[]; bad: string[] } {
  const byCall = new Map(partners.map(p => [p.call, p]))
  const bad: string[] = []
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue
    const next = parsePartner(line)
    const old = next && byCall.get(next.call)
    if (!next || (!old && byCall.size >= MAX_PARTNERS)) bad.push(line.trim())
    // A line without notes keeps the ones already there.
    else byCall.set(next.call, old ? { ...next, notes: next.notes || old.notes, active: old.active } : next)
  }
  return { partners: [...byCall.values()], bad }
}

export type Pick = "next" | "first" | "only"

/** The passes to show: all, or only those shared with a partner. */
export const picked = (passes: readonly Pass[], pick: Pick, isShared: (p: Pass) => boolean) =>
  pick === "only" ? passes.filter(isShared) : passes

/**
 * The pass to select. One the operator chose stays until it ends. After that
 * comes the same satellite again when `stay` is on, then the next shared pass
 * when those go first, then the next pass.
 */
export function choose(
  passes: readonly Pass[], chosen: Pass | null, found: Pass | undefined, pick: Pick, stay: boolean, isShared: (p: Pass) => boolean,
): Pass | undefined {
  if (found) return found
  const wanted = (from: readonly Pass[]) => (pick === "next" ? undefined : from.find(isShared)) ?? from[0]
  const same = stay && chosen ? passes.filter(p => p.satellite === chosen.satellite) : []
  return wanted(same.length ? same : passes)
}
